import assert from 'node:assert/strict';
import test from 'node:test';
import { MockLanguageModelV4 } from 'ai/test';
import { buildCompactedMessages } from '../contextCompaction';
import { compactCattyMessages } from './cattyRuntime';

function createSummaryModel() {
  return new MockLanguageModelV4({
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
}

test('超长章节挤出早期消息时，摘要请求仍包含原目标和能保留的最近章节', async () => {
  const chapter = (title: string) => Array.from(
    { length: 100 },
    (_, index) => `${title}第${index}段：${'转发规则及路由表检查'.repeat(7)}`,
  ).join('\n');
  const goal = '编写网络故障排查手册，重点介绍路由问题';
  const histories = [
    [{ role: 'user' as const, content: goal }],
    buildCompactedMessages({ summary: goal, recentMessages: [{ role: 'user', content: '继续' }] }),
  ];
  for (const prefix of histories) {
    const model = createSummaryModel();
    const result = await compactCattyMessages({
      messages: [
        ...prefix,
        { role: 'assistant', content: chapter('第一章') },
        { role: 'user', content: '继续' },
        { role: 'assistant', content: chapter('第二章') },
        { role: 'user', content: '继续' },
      ],
      sessionId: 'large-history',
      provider: { providerId: 'custom', contextWindow: 10_000 },
      reservedTokens: () => 2_350,
      model,
      abortSignal: new AbortController().signal,
    });
    assert.equal(result.compactedCount, prefix.length + 3);
    const prompt = JSON.stringify(model.doGenerateCalls[0].prompt);
    assert.ok(prompt.includes('编写网络故障排查手册'));
    assert.ok(prompt.includes('第二章'));
    assert.ok(!prompt.includes('第一章第0段'));
  }
});

for (const { scenario, reservedTokens, history } of [
  { scenario: 'excludes the main request tool budget', reservedTokens: 14_000, history: 'short task' },
  // At 10k, 1,600 output tokens and one 150-token prompt reserve leave 8,250
  // for history. A second prompt reserve would drop this ~8,180-token task.
  { scenario: 'reserves the summary prompt once', reservedTokens: 0, history: 'go! '.repeat(8_170) },
]) {
  test(`Catty text-only compaction ${scenario}`, async () => {
    const model = createSummaryModel();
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
