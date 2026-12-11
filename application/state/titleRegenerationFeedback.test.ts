import assert from 'node:assert/strict';
import test from 'node:test';
import { createTitleRegenerationStore, runTitleRegeneration, summarizeTitleRegeneration, type TitleRegenerationProgress } from './titleRegenerationFeedback';
import type { RegenerateSessionTitleResult } from './useAIState';

test('batch outcomes survive the last sidebar unsubscribing during generation', async () => {
  const store = createTitleRegenerationStore();
  let finish!: (result: RegenerateSessionTitleResult) => void;
  const unsubscribe = store.subscribe(() => {});
  const run = store.start(['chat'], new Map([['chat', 'Old']]), () => new Promise(resolve => { finish = resolve; }));
  assert.equal(store.getSnapshot().get('chat')?.state, 'running');
  unsubscribe();
  await store.start(['other'], new Map(), () => { assert.fail('second batch started'); });
  finish({ status: 'error', error: 'Model returned an empty title' });
  await run;
  const reopened = store.subscribe(() => {});
  assert.deepEqual(store.getSnapshot().get('chat'), { state: 'failed', reason: 'emptyResponse' });
  reopened();
});
import type { TitleDiagnosticEvent } from '../../domain/titleDiagnostics';

test('the next queued item starts only when one of the two slots frees', async () => {
  const ids = ['one', 'two', 'three', 'four', 'five'];
  const releases = new Map<string, () => void>();
  const events: TitleDiagnosticEvent[] = [];
  const batch = runTitleRegeneration(ids, new Map(ids.map(id => [id, 'Old'])), (id, _title, observe) =>
    new Promise<RegenerateSessionTitleResult>(resolve => {
      releases.set(id, () => {
        observe({ phase: 'response', finishReason: 'length', hasVisibleText: false, usableTitle: false });
        resolve({ status: 'error', error: 'Model returned an empty title' });
      });
    }), () => {}, event => { events.push(event); });
  assert.deepEqual([...releases.keys()], ids.slice(0, 2));
  releases.get('two')!();
  await Promise.resolve();
  assert.deepEqual([...releases.keys()], ids.slice(0, 3));
  releases.get('three')!();
  await Promise.resolve();
  assert.deepEqual([...releases.keys()], ids.slice(0, 4));
  releases.get('four')!();
  await Promise.resolve();
  assert.deepEqual([...releases.keys()], ids);
  releases.get('five')!();
  releases.get('one')!();
  await batch;
  const results = events.filter(event => event.event === 'item-result');
  assert.deepEqual(results.map(event => event.index), [2, 3, 4, 5, 1]);
  assert.equal(results[0]?.reason, 'emptyResponse');
  assert.equal(results[0]?.finishReason, 'length');
  assert.equal(Math.max(...events.flatMap(event => 'active' in event ? [event.active] : [])), 2);
  assert.equal(events.at(-1)?.event, 'batch-end');
});

test('a mixed batch accounts for every selected session without going above two active calls', async () => {
  const outcomes: RegenerateSessionTitleResult[] = [
    { status: 'updated', title: 'New' },
    { status: 'unchanged', title: 'Old' },
    { status: 'changed', title: 'Manual' },
    { status: 'no-model' },
    { status: 'busy' },
    { status: 'empty' },
    { status: 'error', error: 'private provider response', statusCode: 429 },
  ];
  const titles = new Map(outcomes.map((_, index) => [String(index), 'Old']));
  const marked = new Map<string, TitleRegenerationProgress>();
  let active = 0;
  let peak = 0;
  await runTitleRegeneration([...titles.keys(), 'missing', '0'], titles, async (id, expected) => {
    assert.equal(expected, 'Old');
    peak = Math.max(peak, ++active);
    await new Promise((resolve) => setTimeout(resolve, 1));
    active--;
    return outcomes[Number(id)];
  }, (id, state) => marked.set(id, state));
  assert.equal(peak, 2);
  assert.deepEqual(summarizeTitleRegeneration(marked), {
    total: 8, done: 8, updated: 1, unchanged: 1, skipped: 5, failed: 1,
  });
  assert.deepEqual(marked.get('6'), { state: 'failed', reason: 'rateLimited' });
  assert.deepEqual(marked.get('missing'), { state: 'skipped', reason: 'missing' });
});

test('a rejected item does not swallow the remaining results or make raw errors visible', async () => {
  const ids = ['reject', 'continue'];
  const marked = new Map<string, TitleRegenerationProgress>();
  await runTitleRegeneration(ids, new Map(ids.map((id) => [id, 'Old'])), async (id) => {
    if (id === 'reject') throw new Error('private response body');
    return { status: 'updated', title: 'New' };
  }, (id, state) => marked.set(id, state));
  assert.deepEqual(marked.get('reject'), { state: 'failed', reason: 'requestFailed' });
  assert.equal(marked.get('continue')?.state, 'updated');
});
