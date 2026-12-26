import assert from 'node:assert/strict';
import test from 'node:test';
import { generateText, isStepCount, streamText, tool } from 'ai';
import { z } from 'zod';
import { createBridgeFetchForSDK, createModelFromConfig } from './sdk/providers';
import type { OpenAIChatAssistantFields } from './providerContinuation';

test('delegated bridge fetch rejects absent or substituted turn identity before transport', async (t) => {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'window');
  let requests = 0;
  Object.defineProperty(globalThis, 'window', { configurable: true, value: { netcatty: {
    aiFetch: async () => { requests++; throw Error('Unexpected fixture transport'); },
    aiChatStream: async () => { requests++; throw Error('Unexpected fixture transport'); },
  } } });
  t.after(() => { if (original) Object.defineProperty(globalThis, 'window', original); else Reflect.deleteProperty(globalThis, 'window'); });
  const id = '11111111-1111-4111-8111-111111111111';
  const tag = '22222222-2222-4222-8222-222222222222';
  for (const requestIdPrefix of [undefined, 'sdk_', `agent-model_${tag}_${tag}_`]) {
    const fetch = createBridgeFetchForSDK('synthetic-provider', { requireBridge: true, chatSessionId: `plugin-agent:${id}`, requestIdPrefix });
    await assert.rejects(fetch('http://fixture.invalid/v1/chat/completions', {
      method: 'POST', body: JSON.stringify({ stream: true, messages: [] }),
    }), /Delegated model request identity/);
  }
  assert.equal(requests, 0);
});

test('buffers stream events emitted before the Response stream starts', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  let receivedIdleTimeoutMs: number | undefined;

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        _body: string,
        _providerId?: string,
        idleTimeoutMs?: number,
      ) => {
        receivedIdleTimeoutMs = idleTimeoutMs;
        const emit = dataHandlers.get(requestId);
        assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
        emit(JSON.stringify({
          id: 'chatcmpl-fast-stream',
          object: 'chat.completion.chunk',
          choices: [{ index: 0, delta: { content: 'fast' } }],
        }));
        endHandlers.get(requestId)?.();
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const fetch = createBridgeFetchForSDK('deepseek-custom', {
    streamIdleTimeoutMs: 10 * 60 * 1000,
  });
  const response = await fetch('https://api.example.test/v1/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [{ role: 'user', content: 'hello' }],
    }),
  });

  const text = await response.text();
  assert.match(text, /"content":"fast"/);
  assert.equal(receivedIdleTimeoutMs, 10 * 60 * 1000);
});

test('captures OpenAI-compatible reasoning_content before the tool follow-up request', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const assistantFields: Array<OpenAIChatAssistantFields | undefined> = [];

  const toolCall = {
    id: 'call_1',
    type: 'function',
    function: { name: 'terminal_exec', arguments: '{}' },
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        if (sentBodies.length === 1) {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          emit(JSON.stringify({ choices: [{ index: 0, delta: { reasoning_content: 'need shell ' } }] }));
          emit(JSON.stringify({ choices: [{ index: 0, delta: { reasoning_content: 'context' } }] }));
          emit(JSON.stringify({ choices: [{ index: 0, delta: { tool_calls: [toolCall] } }] }));
        }
        endHandlers.get(requestId)?.();
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const fetch = createBridgeFetchForSDK('deepseek-custom', {
    getOpenAIChatAssistantFields: () => assistantFields,
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [{ role: 'user', content: 'inspect the host' }],
    }),
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [
        { role: 'user', content: 'inspect the host' },
        { role: 'assistant', content: '', tool_calls: [toolCall] },
        { role: 'tool', tool_call_id: 'call_1', content: '{"ok":true}' },
      ],
    }),
  });

  const followUpBody = sentBodies[1];
  const messages = followUpBody.messages as Array<Record<string, unknown>>;
  assert.equal(messages[1].reasoning_content, 'need shell context');
});

test('does not duplicate reasoning_content when tool calls stream across chunks', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const assistantFields: Array<OpenAIChatAssistantFields | undefined> = [];

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        if (sentBodies.length === 1) {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          emit(JSON.stringify({ choices: [{ index: 0, delta: { reasoning_content: 'need shell context' } }] }));
          emit(JSON.stringify({
            choices: [{
              index: 0,
              delta: {
                tool_calls: [{
                  index: 0,
                  id: 'call_1',
                  type: 'function',
                  function: { name: 'terminal_exec', arguments: '' },
                }],
              },
            }],
          }));
          emit(JSON.stringify({
            choices: [{
              index: 0,
              delta: {
                tool_calls: [{
                  index: 0,
                  function: { arguments: '{}' },
                }],
              },
            }],
          }));
        }
        endHandlers.get(requestId)?.();
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const fetch = createBridgeFetchForSDK('deepseek-custom', {
    getOpenAIChatAssistantFields: () => assistantFields,
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [{ role: 'user', content: 'inspect the host' }],
    }),
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [
        { role: 'user', content: 'inspect the host' },
        {
          role: 'assistant',
          content: '',
          tool_calls: [{
            id: 'call_1',
            type: 'function',
            function: { name: 'terminal_exec', arguments: '{}' },
          }],
        },
        { role: 'tool', tool_call_id: 'call_1', content: '{"ok":true}' },
      ],
    }),
  });

  const followUpBody = sentBodies[1];
  const messages = followUpBody.messages as Array<Record<string, unknown>>;
  assert.equal(messages[1].reasoning_content, 'need shell context');
});

test('keeps captured reasoning_content aligned across consecutive tool calls', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const assistantFields: Array<OpenAIChatAssistantFields | undefined> = [];
  const toolCall = (id: string) => ({
    id,
    type: 'function',
    function: { name: 'terminal_exec', arguments: '{}' },
  });

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const emit = dataHandlers.get(requestId);
        assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
        if (sentBodies.length === 1) {
          emit(JSON.stringify({ choices: [{ index: 0, delta: { reasoning_content: 'first tool reasoning' } }] }));
          emit(JSON.stringify({ choices: [{ index: 0, delta: { tool_calls: [toolCall('call_1')] } }] }));
        } else if (sentBodies.length === 2) {
          emit(JSON.stringify({ choices: [{ index: 0, delta: { reasoning_content: 'second tool reasoning' } }] }));
          emit(JSON.stringify({ choices: [{ index: 0, delta: { tool_calls: [toolCall('call_2')] } }] }));
        }
        endHandlers.get(requestId)?.();
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const fetch = createBridgeFetchForSDK('deepseek-custom', {
    getOpenAIChatAssistantFields: () => assistantFields,
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [{ role: 'user', content: 'inspect the host' }],
    }),
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [
        { role: 'user', content: 'inspect the host' },
        { role: 'assistant', content: '', tool_calls: [toolCall('call_1')] },
        { role: 'tool', tool_call_id: 'call_1', content: '{"ok":true}' },
      ],
    }),
  });

  await fetch('https://api.deepseek.com/chat/completions', {
    method: 'POST',
    body: JSON.stringify({
      stream: true,
      messages: [
        { role: 'user', content: 'inspect the host' },
        { role: 'assistant', content: '', tool_calls: [toolCall('call_1')] },
        { role: 'tool', tool_call_id: 'call_1', content: '{"ok":true}' },
        { role: 'assistant', content: '', tool_calls: [toolCall('call_2')] },
        { role: 'tool', tool_call_id: 'call_2', content: '{"ok":true}' },
      ],
    }),
  });

  const secondRequestMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const thirdRequestMessages = sentBodies[2].messages as Array<Record<string, unknown>>;
  assert.equal(secondRequestMessages[1].reasoning_content, 'first tool reasoning');
  assert.equal(thirdRequestMessages[1].reasoning_content, 'first tool reasoning');
  assert.equal(thirdRequestMessages[3].reasoning_content, 'second tool reasoning');
});

test('replays reasoning_content through the SDK tool loop', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const assistantFields: Array<OpenAIChatAssistantFields | undefined> = [];
  const toolCall = {
    index: 0,
    id: 'call_1',
    type: 'function',
    function: { name: 'terminal_exec', arguments: '{}' },
  };

  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'deepseek-v4-flash',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, { reasoning_content: 'need disk ' });
            emitChatChunk(emit, { reasoning_content: 'context' });
            emitChatChunk(emit, { tool_calls: [toolCall] });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { reasoning_content: 'read result' });
            emitChatChunk(emit, { content: 'disk usage is 81%' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const model = createModelFromConfig(
    {
      id: 'deepseek-custom',
      providerId: 'custom',
      name: 'DeepSeek',
      apiKey: 'test-key',
      baseURL: 'https://api.deepseek.com',
      defaultModel: 'deepseek-v4-flash',
      enabled: true,
    },
    { getOpenAIChatAssistantFields: () => assistantFields },
  );

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect disk' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({}),
        execute: async () => ({ ok: true }),
      }),
    },
    stopWhen: isStepCount(2),
    include: { rawChunks: true },
  });

  for await (const _chunk of result.stream) {
    // Drain the stream so the SDK completes the tool loop.
  }

  const followUpBody = sentBodies[1];
  const messages = followUpBody.messages as Array<Record<string, unknown>>;
  assert.equal(messages[1].reasoning_content, 'need disk context');
});

test('continues OpenAI-compatible tool streams when the introductory tool chunk omits id', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-glm-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'glm-5.1',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                type: 'function',
                function: { name: 'terminal_exec', arguments: '' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                function: { arguments: '{}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const model = createModelFromConfig({
    id: 'glm-custom',
    providerId: 'custom',
    name: 'GLM',
    apiKey: 'test-key',
    baseURL: 'https://tokenhub.tencentmaas.com/plan/v3',
    defaultModel: 'glm-5.1',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect the host' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({}),
        execute: async () => ({ ok: true }),
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.equal(text, 'tool completed');
  const followUpMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const assistantMessage = followUpMessages[1] as { tool_calls?: Array<{ id?: string }> };
  const toolMessage = followUpMessages[2] as { tool_call_id?: string };
  assert.ok(assistantMessage.tool_calls?.[0]?.id?.startsWith('call_netcatty_'));
  assert.equal(toolMessage.tool_call_id, assistantMessage.tool_calls?.[0]?.id);
});

test('continues OpenAI-compatible streams when provider chunks omit the top-level id', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'kimi-k2.6',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                type: 'function',
                function: { name: 'terminal_exec', arguments: '' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                function: { arguments: '{}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const model = createModelFromConfig({
    id: 'kimi-custom',
    providerId: 'custom',
    name: 'Kimi',
    apiKey: 'test-key',
    baseURL: 'https://api.moonshot.cn/v1',
    defaultModel: 'kimi-k2.6',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect the host' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({}),
        execute: async () => ({ ok: true }),
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.equal(text, 'tool completed');
  const followUpMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const assistantMessage = followUpMessages[1] as { tool_calls?: Array<{ id?: string }> };
  const toolMessage = followUpMessages[2] as { tool_call_id?: string };
  assert.ok(assistantMessage.tool_calls?.[0]?.id?.startsWith('call_netcatty_'));
  assert.equal(toolMessage.tool_call_id, assistantMessage.tool_calls?.[0]?.id);
});

test('continues DeepSeek-compatible tool streams when empty id, type, and name precede the real tool name', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-one-api-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'deepseek-chat',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                id: '',
                type: '',
                function: { name: '', arguments: '' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                function: { name: 'terminal_exec', arguments: '{"command":"pwd"}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const executedCommands: string[] = [];
  const model = createModelFromConfig({
    id: 'deepseek-one-api',
    providerId: 'custom',
    name: 'DeepSeek One API',
    apiKey: 'test-key',
    baseURL: 'https://one-api.example/v1',
    defaultModel: 'deepseek-chat',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect cwd' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => {
          executedCommands.push(command);
          return { ok: true };
        },
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.deepEqual(executedCommands, ['pwd']);
  assert.equal(text, 'tool completed');
  const followUpMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const assistantMessage = followUpMessages[1] as {
    tool_calls?: Array<{ id?: string; type?: string; function?: { name?: string; arguments?: string } }>;
  };
  const toolMessage = followUpMessages[2] as { tool_call_id?: string };
  assert.ok(assistantMessage.tool_calls?.[0]?.id?.startsWith('call_netcatty_'));
  assert.equal(assistantMessage.tool_calls?.[0]?.type, 'function');
  assert.equal(assistantMessage.tool_calls?.[0]?.function?.name, 'terminal_exec');
  assert.equal(toolMessage.tool_call_id, assistantMessage.tool_calls?.[0]?.id);
});

test('continues DeepSeek-compatible tool streams when later argument chunks keep empty id and type', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-one-api-later-empty-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'deepseek-chat',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                id: '',
                type: '',
                function: { name: 'terminal_exec', arguments: '{"command":' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                id: '',
                type: '',
                function: { name: '', arguments: '"pwd"}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const executedCommands: string[] = [];
  const model = createModelFromConfig({
    id: 'deepseek-one-api',
    providerId: 'custom',
    name: 'DeepSeek One API',
    apiKey: 'test-key',
    baseURL: 'https://one-api.example/v1',
    defaultModel: 'deepseek-chat',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect cwd' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => {
          executedCommands.push(command);
          return { ok: true };
        },
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.deepEqual(executedCommands, ['pwd']);
  assert.equal(text, 'tool completed');
});

test('continues OpenAI-compatible tool streams when arguments arrive before the tool id and name', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-kimi-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'kimi-k2.6',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                type: 'function',
                function: { arguments: '{"command":' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                type: 'function',
                function: { name: 'terminal_exec', arguments: '"which docker"}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const executedCommands: string[] = [];
  const model = createModelFromConfig({
    id: 'kimi-custom',
    providerId: 'custom',
    name: 'Kimi',
    apiKey: 'test-key',
    baseURL: 'https://api.moonshot.cn/v1',
    defaultModel: 'kimi-k2.6',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect docker' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => {
          executedCommands.push(command);
          return { ok: true };
        },
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.deepEqual(executedCommands, ['which docker']);
  assert.equal(text, 'tool completed');
  const followUpMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const assistantMessage = followUpMessages[1] as { tool_calls?: Array<{ id?: string; function?: { arguments?: string } }> };
  assert.ok(assistantMessage.tool_calls?.[0]?.id?.startsWith('call_netcatty_'));
  assert.equal(assistantMessage.tool_calls?.[0]?.function?.arguments, '{"command":"which docker"}');
});

test('recovers tool streams when the first named chunk carries a non-standard tool call type', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitChatChunk = (emit: (data: string) => void, delta: Record<string, unknown>, finishReason?: string) => {
    emit(JSON.stringify({
      id: 'chatcmpl-nonstandard-type-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'deepseek-chat',
      choices: [{ index: 0, delta, finish_reason: finishReason ?? null }],
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                id: 'call_1',
                type: 'tool_call',
                function: { name: 'terminal_exec', arguments: '{"co' },
              }],
            });
            emitChatChunk(emit, {
              tool_calls: [{
                index: 0,
                id: '',
                type: '',
                function: { name: '', arguments: 'mmand":"pwd"}' },
              }],
            });
            emitChatChunk(emit, {}, 'tool_calls');
          } else {
            emitChatChunk(emit, { content: 'tool completed' });
            emitChatChunk(emit, {}, 'stop');
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const executedCommands: string[] = [];
  const model = createModelFromConfig({
    id: 'deepseek-one-api',
    providerId: 'custom',
    name: 'DeepSeek One API',
    apiKey: 'test-key',
    baseURL: 'https://one-api.example/v1',
    defaultModel: 'deepseek-chat',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect cwd' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => {
          executedCommands.push(command);
          return { ok: true };
        },
      }),
    },
    stopWhen: isStepCount(2),
  });

  let text = '';
  for await (const chunk of result.stream) {
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.deepEqual(executedCommands, ['pwd']);
  assert.equal(text, 'tool completed');
  const followUpMessages = sentBodies[1].messages as Array<Record<string, unknown>>;
  const assistantMessage = followUpMessages[1] as {
    tool_calls?: Array<{ id?: string; type?: string; function?: { name?: string; arguments?: string } }>;
  };
  const toolMessage = followUpMessages[2] as { tool_call_id?: string };
  assert.equal(assistantMessage.tool_calls?.[0]?.type, 'function');
  assert.equal(assistantMessage.tool_calls?.[0]?.function?.name, 'terminal_exec');
  assert.equal(toolMessage.tool_call_id, assistantMessage.tool_calls?.[0]?.id);
});

test('re-injects the remembered tool name when the SDK missed the naming chunk', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const sentBodies: Array<Record<string, unknown>> = [];
  const emitRawChunk = (emit: (data: string) => void, choices: unknown[]) => {
    emit(JSON.stringify({
      id: 'chatcmpl-choice-desync-test',
      object: 'chat.completion.chunk',
      created: 1777600000,
      model: 'deepseek-chat',
      choices,
    }));
  };

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (
        requestId: string,
        _url: string,
        _headers: Record<string, string>,
        body: string,
      ) => {
        sentBodies.push(JSON.parse(body));
        const requestNumber = sentBodies.length;
        setTimeout(() => {
          const emit = dataHandlers.get(requestId);
          assert.ok(emit, 'stream data handler should be registered before aiChatStream starts');
          if (requestNumber === 1) {
            emitRawChunk(emit, [
              { index: 0, delta: {}, finish_reason: null },
              {
                index: 1,
                delta: {
                  tool_calls: [{
                    index: 0,
                    id: 'call_1',
                    type: 'function',
                    function: { name: 'terminal_exec', arguments: '{"comm' },
                  }],
                },
                finish_reason: null,
              },
            ]);
            emitRawChunk(emit, [{
              index: 1,
              delta: {
                tool_calls: [{
                  index: 0,
                  function: { arguments: 'and":"pwd"}' },
                }],
              },
              finish_reason: null,
            }]);
            emitRawChunk(emit, [{ index: 0, delta: {}, finish_reason: 'tool_calls' }]);
          } else {
            emitRawChunk(emit, [{ index: 0, delta: { content: 'tool completed' }, finish_reason: null }]);
            emitRawChunk(emit, [{ index: 0, delta: {}, finish_reason: 'stop' }]);
          }
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const executedCommands: string[] = [];
  const model = createModelFromConfig({
    id: 'deepseek-one-api',
    providerId: 'custom',
    name: 'DeepSeek One API',
    apiKey: 'test-key',
    baseURL: 'https://one-api.example/v1',
    defaultModel: 'deepseek-chat',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [{ role: 'user', content: 'inspect cwd' }],
    tools: {
      terminal_exec: tool({
        inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => {
          executedCommands.push(command);
          return { ok: true };
        },
      }),
    },
    stopWhen: isStepCount(2),
  });

  const errorMessages: string[] = [];
  let text = '';
  for await (const chunk of result.fullStream) {
    if (chunk.type === 'error') {
      const error = chunk.error;
      errorMessages.push(error instanceof Error ? error.message : String(error));
    }
    if (chunk.type === 'text-delta') {
      text += chunk.text;
    }
  }

  assert.ok(!errorMessages.some((message) => /Expected 'function\.name'/.test(message)));
  assert.deepEqual(executedCommands, ['pwd']);
  assert.equal(text, 'tool completed');
});

for (const indexes of [[0], [1], [1, 4], [4, 1]]) {
  test(`completes terminal_execute with streamed tool indexes ${indexes.join(',')} (#3274)`, async (t) => {
    const globals = globalThis as unknown as { window?: unknown };
    const originalWindow = globals.window;
    t.after(() => { globals.window = originalWindow; });
    const dataHandlers = new Map<string, (data: string) => void>();
    const endHandlers = new Map<string, () => void>();
    const sentBodies: Array<Record<string, unknown>> = [];
    globals.window = {
      netcatty: {
        aiChatCancel: async () => true,
        onAiStreamData: (id: string, cb: (data: string) => void) => {
          dataHandlers.set(id, cb);
          return () => dataHandlers.delete(id);
        },
        onAiStreamEnd: (id: string, cb: () => void) => {
          endHandlers.set(id, cb);
          return () => endHandlers.delete(id);
        },
        onAiStreamError: () => () => undefined,
        aiChatStream: async (id: string, _url: string, _headers: unknown, body: string) => {
          sentBodies.push(JSON.parse(body));
          const emit = (delta: unknown, finishReason: string | null = null) => dataHandlers.get(id)?.(JSON.stringify({
            id: 'chatcmpl-sparse', object: 'chat.completion.chunk', created: 0, model: 'test',
            choices: [{ index: 0, delta, finish_reason: finishReason }],
          }));
          if (sentBodies.length === 1) {
            emit({ content: 'Checking.' });
            for (const index of indexes) {
              emit({ tool_calls: [{ index, id: `call_${index}`, type: 'function',
                function: { name: 'terminal_execute', arguments: '{"command":' } }] });
            }
            // Interleave continuations in reverse order to verify stable correlation.
            for (const index of [...indexes].reverse()) {
              emit({ tool_calls: [{ index, function: { arguments: `"echo ${index}"}` } }] });
            }
            emit({}, 'tool_calls');
          } else {
            emit({ content: 'Done.' });
            emit({}, 'stop');
          }
          endHandlers.get(id)?.();
          return { ok: true, statusCode: 200, statusText: 'OK' };
        },
      },
    };
    const executed: string[] = [];
    const result = streamText({
      model: createModelFromConfig({ id: 'sparse-test', providerId: 'custom', name: 'Test',
        apiKey: 'test', baseURL: 'https://example.test/v1', defaultModel: 'test', enabled: true }),
      messages: [{ role: 'user', content: 'Check the terminal' }],
      tools: { terminal_execute: tool({ inputSchema: z.object({ command: z.string() }),
        execute: async ({ command }) => { executed.push(command); return { ok: true }; } }) },
      stopWhen: isStepCount(2),
    });
    const errors: unknown[] = [];
    let text = '';
    for await (const part of result.stream) {
      if (part.type === 'error') errors.push(part.error);
      if (part.type === 'text-delta') text += part.text;
    }
    assert.deepEqual(errors, []);
    assert.deepEqual(executed.sort(), indexes.map(index => `echo ${index}`).sort());
    assert.equal(text, 'Checking.Done.');
    assert.equal(sentBodies.length, 2);
    const messages = sentBodies[1].messages as Array<{ role: string; tool_call_id?: string }>;
    assert.deepEqual(messages.filter(message => message.role === 'tool').map(message => message.tool_call_id).sort(),
      indexes.map(index => `call_${index}`).sort());
  });
}

test('non-streaming DeepSeek usage reaches the SDK as cached input', async t => {
  const originalWindow = globalThis.window;
  t.after(() => { globalThis.window = originalWindow; });
  globalThis.window = { netcatty: {
    aiFetch: async () => ({ ok: true, status: 200, data: JSON.stringify({
      id: 'response', object: 'chat.completion', created: 0, model: 'deepseek-chat',
      choices: [{ index: 0, message: { role: 'assistant', content: 'OK' }, finish_reason: 'stop' }],
      usage: { prompt_tokens: 1000, completion_tokens: 1, total_tokens: 1001,
        prompt_cache_hit_tokens: 900, prompt_cache_miss_tokens: 100 },
    }) }),
  } } as unknown as Window & typeof globalThis;
  const result = await generateText({
    model: createModelFromConfig({
      id: 'fixture', providerId: 'custom', name: 'Fixture', enabled: true,
      baseURL: 'https://provider.example.test/v1', apiKey: 'fixture', defaultModel: 'deepseek-chat',
    }),
    prompt: 'hello',
  });
  assert.equal(result.usage.inputTokenDetails.cacheReadTokens, 900);
  assert.equal(result.usage.inputTokenDetails.noCacheTokens, 100);
});

test('replaces lone surrogates before the provider request body is serialized', async (t) => {
  const originalWindow = (globalThis as typeof globalThis & { window?: unknown }).window;
  t.after(() => {
    (globalThis as typeof globalThis & { window?: unknown }).window = originalWindow;
  });

  const dataHandlers = new Map<string, (data: string) => void>();
  const endHandlers = new Map<string, () => void>();
  const rawBodies: string[] = [];

  (globalThis as typeof globalThis & { window?: unknown }).window = {
    netcatty: {
      aiFetch: async () => ({ ok: true, status: 200, data: '{}' }),
      aiChatCancel: async () => true,
      onAiStreamData: (requestId: string, cb: (data: string) => void) => {
        dataHandlers.set(requestId, cb);
        return () => dataHandlers.delete(requestId);
      },
      onAiStreamEnd: (requestId: string, cb: () => void) => {
        endHandlers.set(requestId, cb);
        return () => endHandlers.delete(requestId);
      },
      onAiStreamError: () => () => undefined,
      aiChatStream: async (requestId: string, _url: string, _headers: Record<string, string>, body: string) => {
        rawBodies.push(body);
        setTimeout(() => {
          dataHandlers.get(requestId)?.(JSON.stringify({
            id: 'chatcmpl-test',
            object: 'chat.completion.chunk',
            created: 1777600000,
            model: 'deepseek-v4-flash',
            choices: [{ index: 0, delta: { content: 'ok' }, finish_reason: 'stop' }],
          }));
          endHandlers.get(requestId)?.();
        }, 0);
        return { ok: true, statusCode: 200, statusText: 'OK' };
      },
    },
  };

  const model = createModelFromConfig({
    id: 'deepseek-custom',
    providerId: 'custom',
    name: 'DeepSeek',
    apiKey: 'test-key',
    baseURL: 'https://api.deepseek.com',
    defaultModel: 'deepseek-v4-flash',
    enabled: true,
  });

  const result = streamText({
    model,
    messages: [
      { role: 'user', content: 'read the log' },
      {
        role: 'assistant',
        content: [{ type: 'tool-call', toolCallId: 'call_1', toolName: 'terminal_exec', input: {} }],
      },
      {
        role: 'tool',
        content: [{
          type: 'tool-result',
          toolCallId: 'call_1',
          toolName: 'terminal_exec',
          // A head/tail cut that split 🏆 leaves its low half behind.
          output: { type: 'text', value: '[... long line shortened ...]\udfc6[SOCKS-5006]' },
        }],
      },
    ],
  });
  for await (const _chunk of result.stream) {
    // Drain the stream so the request is sent.
  }

  assert.equal(rawBodies.length, 1);
  assert.doesNotMatch(rawBodies[0], /\\ud[89a-f][0-9a-f]{2}/i);
  assert.match(JSON.parse(rawBodies[0]).messages.at(-1).content, /\]�\[SOCKS-5006\]/);
});

test('SDK stream fetch exposes the 429 wait without retrying the turn (#4933)', async t => {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'window');
  t.after(() => {
    if (original) Object.defineProperty(globalThis, 'window', original);
    else Reflect.deleteProperty(globalThis, 'window');
  });
  let calls = 0;
  Object.defineProperty(globalThis, 'window', { configurable: true, value: { netcatty: {
    onAiStreamData: () => () => {},
    onAiStreamEnd: () => () => {},
    onAiStreamError: () => () => {},
    aiChatStream: async () => {
      calls++;
      return { ok: true, statusCode: 429, statusText: 'limited', retryAfterMs: 4500 };
    },
  } } });
  const response = await createBridgeFetchForSDK('custom')('https://example.test/chat/completions', {
    method: 'POST', body: JSON.stringify({ stream: true }),
  });
  assert.equal(calls, 1);
  assert.equal(response.status, 429);
  assert.equal(response.headers.get('retry-after-ms'), '4500');
  assert.deepEqual(await response.json(), { error: { message: 'limited' } });
});
