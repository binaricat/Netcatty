import assert from 'node:assert/strict';
import test from 'node:test';
import {
  computeCompactionBuffer,
  computeCompactionThreshold,
  computeHistoryBudget,
  computeTotalInputTokens,
  DEFAULT_MAX_OUTPUT_TOKENS,
  shouldCompactByBudget,
} from './contextBudget.ts';
import type { ModelMessage } from 'ai';
import { estimateModelMessagesTokensWithKind, estimateTextTokens } from './tokenEstimator';

test('computeCompactionThreshold reserves output and buffer', () => {
  const threshold = computeCompactionThreshold({
    contextWindow: 128_000,
    maxOutputTokens: 4096,
  });
  const buffer = computeCompactionBuffer(128_000, 4096);
  assert.equal(threshold, 128_000 - 4096 - buffer - 150);
  assert.ok(threshold < 128_000 * 0.85);
});

test('shouldCompactByBudget triggers when total input exceeds threshold', () => {
  const messages: ModelMessage[] = [{ role: 'user', content: 'x'.repeat(400_000) }];
  assert.equal(shouldCompactByBudget({
    messages,
    contextWindow: 128_000,
    maxOutputTokens: 4096,
    providerId: 'openai',
  }), true);
});

test('small context windows include system prompts and full tool schemas in budget pressure', () => {
  const messages: ModelMessage[] = [{ role: 'user', content: 'x'.repeat(22_000) }];
  const input = {
    messages,
    contextWindow: 10_000,
    maxOutputTokens: 1_024,
    providerId: 'openai',
    systemPrompt: 'system guidance '.repeat(250),
    toolDefinitions: [{
      type: 'function',
      name: 'large_schema_tool',
      description: 'A schema with many fields',
      inputSchema: { type: 'object', properties: { field: { type: 'string', description: 'query '.repeat(1_000) } } },
    }],
  };

  assert.equal(shouldCompactByBudget({ ...input, systemPrompt: undefined, toolDefinitions: undefined }), false);
  assert.equal(shouldCompactByBudget(input), true);
});

test('computeTotalInputTokens includes system and tool names', () => {
  const messages: ModelMessage[] = [{ role: 'user', content: 'hello' }];
  const withExtras = computeTotalInputTokens({
    messages,
    systemPrompt: 'system prompt',
    toolNames: ['terminal_execute', 'sftp_read'],
    providerId: 'anthropic',
  });
  const base = computeTotalInputTokens({ messages, providerId: 'anthropic' });
  assert.ok(withExtras > base);
});

test('computeTotalInputTokens projects from reported input and adjusts changed request overhead', () => {
  const previousMessages: ModelMessage[] = [{ role: 'user', content: 'previous request' }];
  const currentMessages: ModelMessage[] = [
    ...previousMessages,
    { role: 'assistant', content: 'tool call arguments: echo hi' },
    { role: 'user', content: 'tool result: done' },
  ];
  const delta = currentMessages.slice(previousMessages.length);
  const deltaTokens = estimateModelMessagesTokensWithKind({ messages: delta, providerId: 'openai' }).tokens;
  const estimated = computeTotalInputTokens({
    messages: currentMessages,
    providerId: 'openai',
    reservedTokens: 900,
    previousRequest: { messages: previousMessages, inputTokens: 1_200, additionalTokens: 200 },
  });

  assert.equal(estimated, 1_200 + deltaTokens + 200);
});

test('computeTotalInputTokens falls back to full estimation after a prefix edit', () => {
  const previousMessages: ModelMessage[] = [{ role: 'user', content: 'original prompt' }];
  const editedMessages: ModelMessage[] = [{ role: 'user', content: 'edited prompt' }];
  const fullEstimate = computeTotalInputTokens({
    messages: editedMessages,
    providerId: 'openai',
    systemPrompt: 'system',
    toolDefinitions: [{ name: 'tool', parameters: { type: 'object' } }],
    reservedTokens: 25,
    previousRequest: { messages: previousMessages, inputTokens: 8_000, additionalTokens: 500 },
  });
  const directEstimate = computeTotalInputTokens({
    messages: editedMessages,
    providerId: 'openai',
    systemPrompt: 'system',
    toolDefinitions: [{ name: 'tool', parameters: { type: 'object' } }],
    reservedTokens: 25,
  });

  assert.equal(fullEstimate, directEstimate);
});

test('invalid input receipts fall back to the complete request estimate', () => {
  const messages: ModelMessage[] = [{ role: 'user', content: 'task' }];
  const input = { messages, reservedTokens: 500 };
  for (const inputTokens of [0, -1, NaN, Infinity, 0.5]) {
    assert.equal(computeTotalInputTokens({
      ...input, previousRequest: { messages, inputTokens },
    }), computeTotalInputTokens(input));
  }
});

test('a large fixed estimate cannot hide pressure from history or exhaust the output reserve', () => {
  const budget = { contextWindow: 10_000, maxOutputTokens: 2_500, fixedTokens: 14_000 };
  const messages: ModelMessage[] = [{ role: 'user', content: 'task' }];
  const pressure = (inputTokens: number, extraText = '') => shouldCompactByBudget({
    ...budget,
    ...computeHistoryBudget({ ...budget, previousRequest: { messages, inputTokens } }),
    messages: [...messages, { role: 'assistant', content: extraText }],
  });
  assert.equal(pressure(5_000), false);
  assert.equal(pressure(5_000, 'x'.repeat(10_000)), true);
  assert.equal(pressure(7_500), true);
  const normal = { ...budget, contextWindow: 128_000 };
  assert.equal(computeHistoryBudget(normal).reservedTokens, normal.fixedTokens);
});

test('computeTotalInputTokens tolerates provider cache metadata changes in an otherwise stable prefix', () => {
  const previousMessages: ModelMessage[] = [{
    role: 'user',
    content: 'cached prompt',
    providerOptions: { anthropic: { cacheControl: { type: 'ephemeral' } } },
  }];
  const currentMessages: ModelMessage[] = [
    { role: 'user', content: 'cached prompt' },
    { role: 'assistant', content: 'new response' },
  ];
  const delta = currentMessages.slice(1);
  const deltaTokens = estimateModelMessagesTokensWithKind({ messages: delta, providerId: 'anthropic' }).tokens;

  assert.equal(computeTotalInputTokens({
    messages: currentMessages,
    providerId: 'anthropic',
    previousRequest: { messages: previousMessages, inputTokens: 500 },
  }), 500 + deltaTokens);
});

test('token estimation gives Chinese context a higher safety estimate than the Latin fallback', () => {
  const latinTokens = estimateTextTokens('a'.repeat(1_000), 'custom');
  const chineseTokens = estimateTextTokens('中'.repeat(1_000), 'custom');
  assert.ok(chineseTokens > latinTokens * 2);
});

test('computeCompactionThreshold keeps a reasonable threshold for small context windows', () => {
  const threshold8k = computeCompactionThreshold({
    contextWindow: 8_192,
    maxOutputTokens: DEFAULT_MAX_OUTPUT_TOKENS,
  });
  assert.ok(threshold8k > 1_000);
  assert.ok(threshold8k < 8_192 * 0.85);

  const threshold4k = computeCompactionThreshold({
    contextWindow: 4_096,
    maxOutputTokens: DEFAULT_MAX_OUTPUT_TOKENS,
  });
  assert.ok(threshold4k > 500);
  assert.ok(threshold4k < 4_096 * 0.85);
});
