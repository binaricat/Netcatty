import assert from 'node:assert/strict';
import test from 'node:test';
import { MockLanguageModelV4 } from 'ai/test';
import { compactCattyMessages } from './cattyRuntime';

for (const { scenario, reservedTokens, history } of [
  { scenario: 'excludes the main request tool budget', reservedTokens: 14_000, history: 'short task' },
  // At 10k, 1,600 output tokens and one 150-token prompt reserve leave 8,250
  // for history. A second prompt reserve would drop this ~8,180-token task.
  { scenario: 'reserves the summary prompt once', reservedTokens: 0, history: 'go! '.repeat(8_170) },
]) {
  test(`Catty text-only compaction ${scenario}`, async () => {
    const model = new MockLanguageModelV4({
      doGenerate: {
        content: [{ type: 'text', text: 'summary' }],
        finishReason: { unified: 'stop', raw: undefined },
        usage: {
          inputTokens: { total: undefined, noCache: undefined, cacheRead: undefined, cacheWrite: undefined },
          outputTokens: { total: undefined, text: undefined, reasoning: undefined },
        },
        warnings: [],
      },
    });
    await compactCattyMessages({
      messages: [
        { role: 'user', content: `ORIGINAL_TASK ${history}` },
        { role: 'assistant', content: 'OK' },
        { role: 'user', content: 'Continue' },
      ],
      sessionId: 'summary-budget',
      provider: { providerId: 'custom', contextWindow: 10_000 },
      reservedTokens: () => reservedTokens,
      protectRecentMessages: 1,
      model,
      abortSignal: new AbortController().signal,
    });

    assert.equal(model.doGenerateCalls.length, 1);
    const [request] = model.doGenerateCalls;
    assert.equal(request.tools?.length ?? 0, 0);
    assert.match(JSON.stringify(request.prompt), /ORIGINAL_TASK/);
  });
}
