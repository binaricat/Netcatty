import assert from 'node:assert/strict';
import test from 'node:test';
import { ToolOutputStore } from '../toolOutputStore';
import {
  buildCattySdkMessages,
  createContinuationContext,
  resolvePersistedAutoCompactionBoundary,
} from './cattyMessageBuilder';
import type { ChatMessage } from '../../types';
import { prepareCattyMessagesForStream } from '../cattyRuntime';
import { mergeAiSessionLists } from '../../../../domain/syncMerge';
import type { AISession } from '../../types';

function buildHistory(messages: ChatMessage[]) {
  return buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', true),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });
}

test('merged turns inside a summarized prefix are replayed instead of skipped', () => {
  const message = (id: string, timestamp: number): ChatMessage => ({ id, role: 'user', content: id, timestamp });
  const compacted: AISession = {
    id: 'chat', title: 'Chat', agentId: 'catty', scope: { type: 'global' }, createdAt: 1, updatedAt: 4,
    messages: [message('first', 1), message('summarized-second', 3), message('recent', 4)],
    contextCompaction: { summary: 'First and second', compactedMessageCount: 2 },
  };
  const incoming = { ...compacted, updatedAt: 2, messages: [message('first', 1), message('remote-added', 2)] };
  const [merged] = mergeAiSessionLists([compacted], [incoming]);
  const replay = buildCattySdkMessages({
    allMessages: merged.messages, contextCompaction: merged.contextCompaction,
    includeCurrentUserMessage: false, trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', true),
    chatSessionId: 'chat', toolOutputStore: new ToolOutputStore(), fieldsByMessage: new Map(),
  });
  assert.deepEqual(replay.map(message => message.content), ['first', 'remote-added', 'summarized-second', 'recent']);
});

test('legacy reasoning parts with an rs_ item id but no encrypted content are dropped from replay', () => {
  const messages: ChatMessage[] = [{
    id: 'assistant-1',
    role: 'assistant',
    content: 'Done.',
    timestamp: 1,
    providerContinuation: {
      source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
      reasoningParts: [
        {
          text: 'legacy reasoning',
          providerOptions: { openai: { itemId: 'rs_legacy' } },
        },
      ],
    },
  }];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 1);
  // With the legacy reasoning part dropped, only text remains, so the
  // assistant content collapses to a plain string.
  assert.equal(sdkMessages[0].content, 'Done.');
});

test('reasoning parts with encrypted content and non-OpenAI reasoning parts survive replay', () => {
  const messages: ChatMessage[] = [{
    id: 'assistant-1',
    role: 'assistant',
    content: 'Done.',
    timestamp: 1,
    providerContinuation: {
      source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
      reasoningParts: [
        {
          text: 'replayable reasoning',
          providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: 'enc-abc' } },
        },
        {
          text: 'plain reasoning',
        },
      ],
    },
  }];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 1);
  const content = sdkMessages[0].content;
  assert.ok(Array.isArray(content));
  assert.deepEqual(
    content.map((part) => (part as { type: string; text?: string }).text),
    ['replayable reasoning', 'plain reasoning', 'Done.'],
  );
});

test('an unreplayable reasoning item discards the whole tool-call exchange from replay', () => {
  const toolCall = { id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } };
  const toolResult = {
    toolCallId: 'call-1',
    content: 'output',
  };
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [
          {
            text: 'legacy reasoning',
            providerOptions: { openai: { itemId: 'rs_legacy' } },
          },
        ],
      },
      toolCalls: [toolCall],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [toolResult],
    },
    {
      id: 'assistant-2',
      role: 'assistant',
      content: 'All done.',
      timestamp: 4,
    },
  ];

  const sdkMessages = buildHistory(messages);

  // The tool-call/tool-result exchange is discarded entirely; only the plain
  // assistant text messages survive replay.
  assert.equal(sdkMessages.length, 2);
  assert.equal(sdkMessages[0].content, 'Running it.');
  assert.equal(sdkMessages[1].content, 'All done.');

  const chatMessages = buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', false),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });
  assert.equal(chatMessages.length, 3);
  assert.equal(chatMessages[1].role, 'tool');
});

test('a Responses model switch discards a reasoning-backed tool exchange from the old source', () => {
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [{
          text: 'replayable only for the original model',
          providerOptions: {
            openai: { itemId: 'rs_old_model', reasoningEncryptedContent: 'enc-old-model' },
          },
        }],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
  ];
  const buildForModel = (usesOpenAIResponses: boolean) => buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext(
      'provider-1',
      'openai',
      'model-2',
      usesOpenAIResponses,
    ),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });

  const responsesMessages = buildForModel(true);
  assert.deepEqual(responsesMessages, [{ role: 'assistant', content: 'Running it.' }]);

  // Chat Completions does not require a Responses reasoning item alongside
  // the generic call/result pair, so keep the existing cross-model behavior.
  const chatMessages = buildForModel(false);
  assert.equal(chatMessages.length, 2);
  assert.equal(chatMessages[1].role, 'tool');
});

test('a Responses provider switch keeps a non-OpenAI reasoning tool exchange', () => {
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'claude' },
        reasoningParts: [{
          text: 'prior Anthropic thinking',
          providerOptions: { anthropic: { signature: 'sig-1' } },
        }],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
  ];

  const sdkMessages = buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('openai-1', 'openai', 'gpt-5', true),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });

  assert.equal(sdkMessages.length, 2);
  const assistantContent = sdkMessages[0].content;
  assert.ok(Array.isArray(assistantContent));
  assert.deepEqual(
    assistantContent.map(part => part.type),
    ['text', 'tool-call'],
  );
  assert.equal(sdkMessages[1].role, 'tool');
});

test('metadata-free Responses reasoning discards its paired tool exchange', () => {
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [{ text: 'relay reasoning without replay metadata' }],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
  ];

  const responsesMessages = buildHistory(messages);
  assert.deepEqual(responsesMessages, [{ role: 'assistant', content: 'Running it.' }]);

  const responsesAfterModelSwitch = buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-2', true),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });
  assert.deepEqual(
    responsesAfterModelSwitch,
    [{ role: 'assistant', content: 'Running it.' }],
  );

  const chatMessages = buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', false),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });
  assert.equal(chatMessages.length, 2);
  assert.equal(chatMessages[1].role, 'tool');
});

test('same-provider Chat to Responses switches keep the generic tool exchange', () => {
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [{ text: 'OpenAI Chat reasoning' }],
        openAIChatAssistantFields: { reasoning_content: 'OpenAI Chat reasoning' },
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
  ];

  for (const modelId of ['model-1', 'model-2']) {
    const responsesMessages = buildCattySdkMessages({
      allMessages: messages,
      includeCurrentUserMessage: false,
      trimmed: '',
      continuationContext: createContinuationContext('provider-1', 'openai', modelId, true),
      chatSessionId: 'chat-1',
      toolOutputStore: new ToolOutputStore(),
      fieldsByMessage: new Map(),
    });

    assert.equal(responsesMessages.length, 2);
    const assistantContent = responsesMessages[0].content;
    assert.ok(Array.isArray(assistantContent));
    assert.deepEqual(
      assistantContent.map(part => part.type),
      ['text', 'tool-call'],
    );
    assert.equal(responsesMessages[1].role, 'tool');
  }
});

test('a durable summary survives when storage trimming shifts its boundary to zero', () => {
  const sdkMessages = buildCattySdkMessages({
    allMessages: [{
      id: 'recent-user',
      role: 'user',
      content: 'What should I do next?',
      timestamp: 1,
    }],
    contextCompaction: {
      summary: 'Earlier work completed the deployment.',
      compactedMessageCount: 0,
    },
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', true),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });

  assert.equal(sdkMessages.length, 3);
  assert.match(String(sdkMessages[0].content), /Earlier work completed the deployment/);
  assert.equal(sdkMessages[2].content, 'What should I do next?');
});

test('tool exchanges with replayable reasoning are kept intact', () => {
  const toolCall = { id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } };
  const toolResult = {
    toolCallId: 'call-1',
    content: 'output',
  };
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [
          {
            text: 'replayable reasoning',
            providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: 'enc-abc' } },
          },
        ],
      },
      toolCalls: [toolCall],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [toolResult],
    },
  ];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 2);
  const assistantContent = sdkMessages[0].content;
  assert.ok(Array.isArray(assistantContent));
  assert.deepEqual(
    assistantContent.map((part) => (part as { type: string }).type),
    ['reasoning', 'text', 'tool-call'],
  );
  assert.equal(sdkMessages[1].role, 'tool');
});

test('final Responses preparation preserves encrypted reasoning for a tool exchange', () => {
  const toolCall = { id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } };
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [{
          text: 'replayable reasoning',
          providerOptions: {
            openai: { itemId: 'rs_new', reasoningEncryptedContent: 'enc-abc' },
          },
        }],
      },
      toolCalls: [toolCall],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
  ];

  const built = buildHistory(messages);
  const prepared = prepareCattyMessagesForStream(built, { preserveReasoning: true });
  const assistantContent = prepared[0].content;
  assert.ok(Array.isArray(assistantContent));
  const reasoning = assistantContent.find(part => part.type === 'reasoning');
  assert.deepEqual(reasoning?.providerOptions?.openai, {
    itemId: 'rs_new',
    reasoningEncryptedContent: 'enc-abc',
  });

  const defaultPrepared = prepareCattyMessagesForStream(built);
  const defaultAssistantContent = defaultPrepared[0].content;
  assert.ok(Array.isArray(defaultAssistantContent));
  assert.equal(defaultAssistantContent.some(part => part.type === 'reasoning'), false);
});

test('freshly streamed reasoning fragments with a null start payload keep the tool exchange', () => {
  // Mirrors a live `@ai-sdk/openai` Responses stream (store: false): the
  // reasoning-start fragment carries only the item id with
  // `reasoningEncryptedContent: null`, deltas omit the key, and the ciphertext
  // arrives on the reasoning-end fragment. The merge keeps both fragments for
  // the same item, which must still replay.
  const toolCall = { id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } };
  const toolResult = {
    toolCallId: 'call-1',
    content: 'output',
  };
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [
          {
            text: '',
            providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: null } },
          },
          {
            text: 'replayable reasoning',
            providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: 'enc-abc' } },
          },
        ],
      },
      toolCalls: [toolCall],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [toolResult],
    },
  ];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 2);
  const assistantContent = sdkMessages[0].content;
  assert.ok(Array.isArray(assistantContent));
  // The empty ID-only start fragment is dropped from the replayed content;
  // the encrypted fragment for the same item carries the ciphertext.
  assert.deepEqual(
    assistantContent.map((part) => (part as { type: string }).type),
    ['reasoning', 'text', 'tool-call'],
  );
  assert.equal(sdkMessages[1].role, 'tool');
});

test('every text fragment of a multi-fragment replayable reasoning item is kept', () => {
  // A Responses reasoning item with several summary parts gives every
  // fragment the same item id; the ciphertext arrives only on the final
  // `output_item.done` fragment. Replayability is per item id, so all text
  // fragments of the item must survive the replay filter.
  const messages: ChatMessage[] = [{
    id: 'assistant-1',
    role: 'assistant',
    content: 'Done.',
    timestamp: 1,
    providerContinuation: {
      source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
      reasoningParts: [
        {
          text: 'first summary',
          providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: null } },
        },
        {
          text: 'second summary',
          providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: null } },
        },
        {
          text: '',
          providerOptions: { openai: { itemId: 'rs_new', reasoningEncryptedContent: 'enc-abc' } },
        },
      ],
    },
  }];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 1);
  const content = sdkMessages[0].content;
  assert.ok(Array.isArray(content));
  assert.deepEqual(
    content.map((part) => (part as { type: string; text?: string }).text),
    ['first summary', 'second summary', '', 'Done.'],
  );
});

test('an item id whose every fragment lacks ciphertext still discards the tool exchange', () => {
  const toolCall = { id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } };
  const toolResult = {
    toolCallId: 'call-1',
    content: 'output',
  };
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'provider-1', providerType: 'openai', modelId: 'model-1' },
        reasoningParts: [
          {
            text: 'legacy reasoning',
            providerOptions: { openai: { itemId: 'rs_legacy', reasoningEncryptedContent: null } },
          },
        ],
      },
      toolCalls: [toolCall],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [toolResult],
    },
  ];

  const sdkMessages = buildHistory(messages);

  assert.equal(sdkMessages.length, 1);
  assert.equal(sdkMessages[0].content, 'Running it.');
});

test('Anthropic-format signed thinking survives build and stream preparation', () => {
  // Anthropic-compatible providers (including DeepSeek's /anthropic endpoint)
  // validate signed thinking blocks: prior assistant turns must echo back
  // content[type=thinking] with their signature on every request that carries
  // tools, or they reject the turn with 400 "The `content[].thinking` in the
  // thinking mode must be passed back to the API". The turn driver preserves
  // reasoning for anthropic-style providers, so the signed thinking block
  // replayed here must survive final stream preparation.
  const messages: ChatMessage[] = [
    {
      id: 'assistant-1',
      role: 'assistant',
      content: 'Running it.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'deepseek-v4-flash' },
        reasoningParts: [{
          text: 'prior thinking',
          providerOptions: { anthropic: { signature: 'sig-abc' } },
        }],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 2,
      toolResults: [{ toolCallId: 'call-1', content: 'output' }],
    },
    {
      id: 'assistant-2',
      role: 'assistant',
      content: 'All done.',
      timestamp: 4,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'deepseek-v4-flash' },
        reasoningParts: [{
          text: 'final thinking',
          providerOptions: { anthropic: { signature: 'sig-xyz' } },
        }],
      },
    },
  ];

  const built = buildCattySdkMessages({
    allMessages: messages,
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('anthropic-1', 'anthropic', 'deepseek-v4-flash'),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });
  const prepared = prepareCattyMessagesForStream(built, { preserveReasoning: true });

  const toolExchangeContent = prepared[0].content;
  assert.ok(Array.isArray(toolExchangeContent));
  assert.deepEqual(
    toolExchangeContent.map(part => part.type),
    ['reasoning', 'text', 'tool-call'],
  );
  const toolThinking = toolExchangeContent.find(part => part.type === 'reasoning');
  assert.deepEqual(toolThinking?.providerOptions?.anthropic, { signature: 'sig-abc' });

  const plainContent = prepared.at(-1).content;
  assert.ok(Array.isArray(plainContent));
  const plainThinking = plainContent.find(part => part.type === 'reasoning');
  assert.equal(plainThinking?.text, 'final thinking');
  assert.deepEqual(plainThinking?.providerOptions?.anthropic, { signature: 'sig-xyz' });
});

test('durable summary skips Anthropic signed thinking on the retained tail (#4073)', () => {
  // Durable compaction injects a synthetic summary and keeps the recent tail.
  // Replaying signed thinking on that tail would 400 (prefix binding). Unsigned
  // reasoning may still be replayed.
  const messages: ChatMessage[] = [
    {
      id: 'assistant-old',
      role: 'assistant',
      content: 'Earlier.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'claude-opus-4-5' },
        reasoningParts: [{
          text: 'compacted thinking',
          providerOptions: { anthropic: { signature: 'sig-old' } },
        }],
      },
    },
    {
      id: 'assistant-tail',
      role: 'assistant',
      content: 'Recent reply.',
      timestamp: 2,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'claude-opus-4-5' },
        reasoningParts: [
          {
            text: 'signed recent',
            providerOptions: { anthropic: { signature: 'sig-tail' } },
          },
          { text: 'unsigned recent' },
        ],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [{ toolCallId: 'call-1', content: 'ok' }],
    },
  ];

  const built = buildCattySdkMessages({
    allMessages: messages,
    contextCompaction: {
      summary: 'Earlier work finished.',
      compactedMessageCount: 1,
    },
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('anthropic-1', 'anthropic', 'claude-opus-4-5'),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
  });

  assert.match(String(built[0].content), /Earlier work finished/);
  const tailAssistant = built.find((m) => m.role === 'assistant' && Array.isArray(m.content)
    && (m.content as { type?: string }[]).some((p) => p.type === 'tool-call'));
  assert.ok(tailAssistant);
  const parts = tailAssistant!.content as {
    type: string;
    text?: string;
    providerOptions?: { anthropic?: { signature?: string } };
  }[];
  const reasoning = parts.filter((p) => p.type === 'reasoning');
  assert.equal(reasoning.length, 1, 'only unsigned reasoning should remain');
  assert.equal(reasoning[0].text, 'unsigned recent');
  assert.equal(reasoning[0].providerOptions?.anthropic?.signature, undefined);
  for (const part of parts) {
    if (part.type === 'reasoning') {
      assert.equal(part.providerOptions?.anthropic?.signature, undefined);
    }
  }
});

test('durable summary keeps Anthropic signed thinking for DeepSeek (#4074 P2)', () => {
  // DeepSeek Anthropic-compat requires thinking blocks with replayed tool calls.
  // Even with a durable summary (prefix mutate), do not strip signed thinking.
  const messages: ChatMessage[] = [
    {
      id: 'assistant-old',
      role: 'assistant',
      content: 'Earlier.',
      timestamp: 1,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'deepseek-v4-flash' },
        reasoningParts: [{
          text: 'compacted thinking',
          providerOptions: { anthropic: { signature: 'sig-old' } },
        }],
      },
    },
    {
      id: 'assistant-tail',
      role: 'assistant',
      content: 'Recent reply.',
      timestamp: 2,
      providerContinuation: {
        source: { providerConfigId: 'anthropic-1', providerType: 'anthropic', modelId: 'deepseek-v4-flash' },
        reasoningParts: [
          {
            text: 'signed recent',
            providerOptions: { anthropic: { signature: 'sig-tail' } },
          },
          { text: 'unsigned recent' },
        ],
      },
      toolCalls: [{ id: 'call-1', name: 'terminal_execute', arguments: { command: 'ls' } }],
    },
    {
      id: 'tool-1',
      role: 'tool',
      content: '',
      timestamp: 3,
      toolResults: [{ toolCallId: 'call-1', content: 'ok' }],
    },
  ];

  const built = buildCattySdkMessages({
    allMessages: messages,
    contextCompaction: {
      summary: 'Earlier work finished.',
      compactedMessageCount: 1,
    },
    includeCurrentUserMessage: false,
    trimmed: '',
    continuationContext: createContinuationContext('anthropic-1', 'anthropic', 'deepseek-v4-flash'),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
    allowStripAnthropicSignedThinking: false,
  });

  assert.match(String(built[0].content), /Earlier work finished/);
  const tailAssistant = built.find((m) => m.role === 'assistant' && Array.isArray(m.content)
    && (m.content as { type?: string }[]).some((p) => p.type === 'tool-call'));
  assert.ok(tailAssistant);
  const parts = tailAssistant!.content as {
    type: string;
    text?: string;
    providerOptions?: { anthropic?: { signature?: string } };
  }[];
  const reasoning = parts.filter((p) => p.type === 'reasoning');
  assert.equal(reasoning.length, 2, 'signed + unsigned reasoning must both remain for DeepSeek');
  const signed = reasoning.find((p) => p.providerOptions?.anthropic?.signature === 'sig-tail');
  assert.ok(signed, 'signed thinking must survive when allowStrip is false');
  assert.equal(signed!.text, 'signed recent');
  assert.ok(reasoning.some((p) => p.text === 'unsigned recent'));
});


test('prepareCattyMessagesForStream does not return [] when prune empties reasoning-only history (#4102)', () => {
  const reasoningOnly = [
    {
      role: 'assistant' as const,
      content: [{ type: 'reasoning' as const, text: 'plan the ping' }],
    },
    {
      role: 'assistant' as const,
      content: [{ type: 'reasoning' as const, text: 'then run it' }],
    },
  ];
  const prepared = prepareCattyMessagesForStream(reasoningOnly);
  assert.ok(prepared.length > 0, 'must not hand AI SDK an empty messages array');
  assert.equal(prepared.length, reasoningOnly.length);
  assert.equal(
    (prepared[0].content as { type: string }[]).some((part) => part.type === 'reasoning'),
    true,
    'fallback keeps original reasoning when strip-all would empty the prompt',
  );
});

test('prepareCattyMessagesForStream still strips reasoning when other content remains (#4102)', () => {
  const mixed = [
    { role: 'user' as const, content: 'ping www.baidu.com -c 4' },
    {
      role: 'assistant' as const,
      content: [
        { type: 'reasoning' as const, text: 'plan' },
        { type: 'text' as const, text: 'running it' },
        {
          type: 'tool-call' as const,
          toolCallId: 'call-1',
          toolName: 'terminal_execute',
          input: { command: 'ping www.baidu.com -c 4' },
        },
      ],
    },
  ];
  const prepared = prepareCattyMessagesForStream(mixed);
  assert.equal(prepared.length, 2);
  assert.equal(prepared[0].role, 'user');
  const assistantContent = prepared[1].content;
  assert.ok(Array.isArray(assistantContent));
  assert.equal(assistantContent.some((part) => part.type === 'reasoning'), false);
  assert.equal(assistantContent.some((part) => part.type === 'text'), true);
  assert.equal(assistantContent.some((part) => part.type === 'tool-call'), true);
});

test('prepareCattyMessagesForStream leaves a true empty input empty', () => {
  assert.deepEqual(prepareCattyMessagesForStream([]), []);
});

test('buildCattySdkMessages tracks uiEndIndices and resolvePersistedAutoCompactionBoundary maps exact UI counts (#4832)', () => {
  const uiMessages: ChatMessage[] = [
    { id: 'u0', role: 'user', content: 'Original task', timestamp: 1 },
    { id: 'a1', role: 'assistant', content: 'Chapter 1', timestamp: 2 },
    { id: 'sys', role: 'system', content: 'ignored', timestamp: 3 },
    { id: 'u2', role: 'user', content: '继续', timestamp: 4 },
    { id: 'a3', role: 'assistant', content: 'Chapter 2', timestamp: 5 },
  ];
  const uiEndIndices: Array<number | undefined> = [];
  const sdkMessages = buildCattySdkMessages({
    allMessages: uiMessages,
    includeCurrentUserMessage: true,
    trimmed: '继续',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', false),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
    uiEndIndices,
  });

  // 跳过系统消息，当前输入尚无历史索引。
  assert.equal(sdkMessages.length, 5);
  assert.deepEqual(uiEndIndices, [1, 2, 4, 5, undefined]);
  assert.equal(
    resolvePersistedAutoCompactionBoundary({
      uiMessages,
      sdkUiEndIndices: uiEndIndices,
      compactedSdkMessageCount: 4,
    }),
    5,
  );
  assert.equal(
    resolvePersistedAutoCompactionBoundary({
      uiMessages,
      sdkUiEndIndices: uiEndIndices,
      compactedSdkMessageCount: 4,
      integrityAdjusted: true,
    }),
    null,
  );
  assert.equal(
    resolvePersistedAutoCompactionBoundary({
      uiMessages,
      sdkUiEndIndices: uiEndIndices,
      compactedSdkMessageCount: 5,
    }),
    null,
  );

  const chainedUiEndIndices: Array<number | undefined> = [];
  buildCattySdkMessages({
    allMessages: uiMessages,
    contextCompaction: { summary: 'Prior summary', compactedMessageCount: 2 },
    includeCurrentUserMessage: true,
    trimmed: '继续',
    continuationContext: createContinuationContext('provider-1', 'openai', 'model-1', false),
    chatSessionId: 'chat-1',
    toolOutputStore: new ToolOutputStore(),
    fieldsByMessage: new Map(),
    uiEndIndices: chainedUiEndIndices,
  });
  assert.deepEqual(chainedUiEndIndices, [2, 2, 4, 5, undefined]);
  assert.equal(
    resolvePersistedAutoCompactionBoundary({
      uiMessages,
      sdkUiEndIndices: chainedUiEndIndices,
      compactedSdkMessageCount: 1,
    }),
    null,
  );
  assert.equal(
    resolvePersistedAutoCompactionBoundary({
      uiMessages,
      sdkUiEndIndices: chainedUiEndIndices,
      compactedSdkMessageCount: 4,
    }),
    5,
  );
});
