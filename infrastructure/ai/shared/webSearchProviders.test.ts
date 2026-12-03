import assert from 'node:assert/strict';
import test from 'node:test';
import { isWebSearchReady, type WebSearchConfig } from '../types';
import { executeWebSearch } from './toolExecutors';

const config: WebSearchConfig = { providerId: 'deepseek', enabled: true, apiKey: 'encrypted-test-key' };

function createDeps(aiFetch: (...args: unknown[]) => Promise<unknown>, apiHost?: string) {
  return {
    bridge: { aiExec: async () => ({ ok: true }), aiFetch },
    context: { sessions: [] },
    permissionMode: 'observer' as const,
    webSearchConfig: { ...config, apiHost },
  };
}

test('DeepSeek web search uses the bridge key and returns ranked summaries to the agent', async (t) => {
  assert.equal(isWebSearchReady({ ...config, apiKey: undefined }), false);
  assert.equal(isWebSearchReady(config), true);
  const results = [
    { title: 'First', url: 'https://example.com/a', summary: 'Long summary', snippet: 'Short summary' },
    { title: 'Second', url: 'https://example.com/b', summary: '', snippet: 'Snippet only' },
  ];
  const aiFetch = t.mock.fn(async () => ({ ok: true, data: JSON.stringify({ results }) }));
  const query = 'site:example.com "release notes"';
  const response = await executeWebSearch(createDeps(aiFetch), { query, maxResults: 2 });
  assert.deepEqual(aiFetch.mock.calls.map(call => call.arguments), [[
    'https://api.deepseek.com/v1/tools/search', 'POST',
    { 'Content-Type': 'application/json', Authorization: 'Bearer __WEB_SEARCH_KEY__' },
    JSON.stringify({ query, count: 2 }),
  ]]);
  assert.deepEqual(response, { ok: true, data: { results: [
    { title: 'First', url: 'https://example.com/a', content: 'Long summary' },
    { title: 'Second', url: 'https://example.com/b', content: 'Snippet only' },
  ] } });
});

test('DeepSeek accepts 128 Unicode code points and a versioned proxy URL', async (t) => {
  const aiFetch = t.mock.fn(async () => ({ ok: true, data: '{"results":[]}' }));
  const deps = createDeps(aiFetch, 'https://proxy.example.com/deepseek/v1/');
  const query = '🌐'.repeat(128);
  assert.deepEqual(await executeWebSearch(deps, { query }), { ok: true, data: { results: [] } });
  for (const invalid of ['   ', query + 'a']) {
    const response = await executeWebSearch(deps, { query: invalid });
    assert.equal(response.ok, false);
    assert.match(response.error, /1 to 128 Unicode characters/);
  }
  assert.equal(aiFetch.mock.callCount(), 1);
  assert.equal(aiFetch.mock.calls[0].arguments.at(0), 'https://proxy.example.com/deepseek/v1/tools/search');
});
