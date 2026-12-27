import assert from 'node:assert/strict';
import test from 'node:test';
import { isTrivialContinuationPrompt, SessionStateStore } from './sessionState.ts';

test('SessionStateStore tracks terminal commands and reinjection text', () => {
  const store = new SessionStateStore();
  store.mergeFromUserGoal('chat-1', 'Fix nginx upstream timeout');
  store.updateFromToolResult(
    'chat-1',
    'terminal_execute',
    { sessionId: 'sess-1', command: 'tail -n 100 /var/log/nginx/error.log' },
    'upstream timed out',
    false,
  );

  const text = store.toReinjectionText('chat-1');
  assert.ok(text?.includes('Fix nginx upstream timeout'));
  assert.ok(text?.includes('sess-1'));
  assert.ok(text?.includes('tail -n 100'));
});

test('SessionStateStore records tool errors as blockers', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1',
    'terminal_execute',
    { sessionId: 'sess-1', command: 'systemctl restart nginx' },
    '{ "error": "Job failed" }',
    true,
  );
  const text = store.toReinjectionText('chat-1');
  assert.ok(text?.includes('Open blockers'));
});

test('SessionStateStore restores active background jobs and poll cursors', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1',
    'terminal_start',
    { sessionId: 'sess-1', command: 'npm run dev' },
    JSON.stringify({ ok: true, jobId: 'job-1', status: 'running', nextOffset: 0 }),
  );
  store.updateFromToolResult(
    'chat-1',
    'terminal_poll',
    { jobId: 'job-1', offset: 0 },
    JSON.stringify({ ok: true, jobId: 'job-1', status: 'running', nextOffset: 420 }),
  );

  const state = store.get('chat-1');
  assert.equal(state.version, 1);
  assert.equal(state.activeJobs['job-1'].nextOffset, 420);
  const text = store.toReinjectionText('chat-1') ?? '';
  assert.match(text, /job-1/);
  assert.match(text, /offset=420/);
  assert.match(text, /poll the existing job/i);
  assert.match(text, /do not restart/i);
  assert.match(text, /unverified after compaction/i);
});

test('SessionStateStore drops a remembered job after poll reports it missing', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1', 'terminal_start', { sessionId: 'sess-1', command: 'npm run dev' },
    JSON.stringify({ jobId: 'job-lost', status: 'running' }), false,
  );
  store.updateFromToolResult(
    'chat-1', 'terminal_poll', { jobId: 'job-lost', offset: 0 },
    JSON.stringify({ error: 'Job not found' }), true,
  );
  assert.equal(store.get('chat-1').activeJobs['job-lost'], undefined);
  assert.doesNotMatch(store.toReinjectionText('chat-1') ?? '', /Remembered terminal jobs/);
});

test('SessionStateStore preserves a running job after a transient poll error', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1', 'terminal_start', { sessionId: 'sess-1', command: 'npm run dev' },
    JSON.stringify({ jobId: 'job-running', status: 'running', nextOffset: 420 }), false,
  );
  store.updateFromToolResult(
    'chat-1', 'terminal_poll', { jobId: 'job-running', offset: 420 },
    JSON.stringify({ error: 'temporary IPC timeout' }), true,
  );

  const job = store.get('chat-1').activeJobs['job-running'];
  assert.equal(job.status, 'unverified');
  assert.equal(job.nextOffset, 420);
  assert.match(store.toReinjectionText('chat-1') ?? '', /job-running/);
  assert.match(store.toReinjectionText('chat-1') ?? '', /do not restart/i);
});

test('SessionStateStore drops a job after poll confirms cancellation', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1', 'terminal_start', { sessionId: 'sess-1', command: 'npm run dev' },
    JSON.stringify({ jobId: 'job-cancelled', status: 'running' }), false,
  );
  store.updateFromToolResult(
    'chat-1', 'terminal_poll', { jobId: 'job-cancelled', offset: 0 },
    JSON.stringify({ jobId: 'job-cancelled', status: 'cancelled', error: 'Cancelled' }), true,
  );

  assert.equal(store.get('chat-1').activeJobs['job-cancelled'], undefined);
});

test('bulk jobs retain their batch and per-job cursors through compaction and partial stops', () => {
  const store = new SessionStateStore();
  const jobs = Array.from({ length: 7 }, (_, i) => ({ jobId: 'job-' + i, sessionId: 's' + i, status: 'running' }));
  const start = { bulkId: 'batch-1', jobs: [...jobs, { status: 'not_started', sessionId: 'missing' }] };
  store.updateFromToolResult('chat', 'terminal_start_bulk', { command: 'make' }, JSON.stringify(start));
  assert.equal(Object.keys(store.get('chat').activeJobs).length, 7);
  assert.equal(store.get('chat').activeJobs['job-0'].command, 'make');
  store.updateFromToolResult('chat', 'terminal_poll_bulk', { bulkId: 'batch-1' }, JSON.stringify({
    jobs: [{ ...jobs[0], nextOffset: 123 }, { ...jobs[1], status: 'completed' },
      { ...jobs[2], status: 'unavailable', error: 'temporary timeout' }],
  }));
  store.updateFromToolResult('chat', 'terminal_start_bulk', {}, JSON.stringify({ ...start, replayedCompletedResult: true }));
  const summary = store.toReinjectionText('chat') ?? '';
  assert.match(summary, /terminal_poll_bulk/);
  assert.match(summary, /bulkId=batch-1.*"job-0":123.*"job-6":0/);
  assert.doesNotMatch(summary, /job-1/);
  assert.equal(store.get('chat').activeJobs['job-2'].status, 'unverified');
  store.updateFromToolResult('chat', 'terminal.stopBulk', {}, JSON.stringify({
    jobs: [{ ...jobs[0], status: 'stopping' }, { ...jobs[2], status: 'cancelled' }],
  }));
  assert.equal(store.get('chat').activeJobs['job-0'].status, 'stopping');
  assert.equal(store.get('chat').activeJobs['job-0'].nextOffset, 123);
  assert.equal(store.get('chat').activeJobs['job-2'], undefined);
});

test('bulk polling updates jobs created by separate starts', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult('chat', 'terminal_start', { sessionId: 's', command: 'make' }, '{"jobId":"one"}');
  store.updateFromToolResult('chat', 'terminal.pollBulk', {}, JSON.stringify({
    jobs: [{ jobId: 'one', status: 'running', nextOffset: 77 }],
  }));
  assert.equal(store.get('chat').activeJobs.one.command, 'make');
  assert.equal(store.get('chat').activeJobs.one.nextOffset, 77);
  store.updateFromToolResult('chat', 'terminal_poll_bulk', {}, JSON.stringify({
    jobs: [{ jobId: 'one', status: 'unavailable', error: 'Background job not found' }],
  }));
  assert.deepEqual(store.get('chat').activeJobs, {});
});

test('SessionStateStore records the last terminal screen range read', () => {
  const store = new SessionStateStore();
  store.updateFromToolResult(
    'chat-1',
    'terminal_read_context',
    { sessionId: 'sess-1', range: 'tail', startLine: 80, maxLines: 20 },
    JSON.stringify({ ok: true, sessionId: 'sess-1', startLine: 80, endLine: 99 }),
  );

  assert.deepEqual(store.get('chat-1').terminalReadCursors['sess-1'], {
    range: 'tail',
    startLine: 80,
    endLine: 99,
  });
});

test('SessionStateStore reinjects edited files and unfinished plan items', () => {
  const store = new SessionStateStore();
  store.mergeFileChanges('chat-1', ['/repo/src/a.ts', '/repo/src/b.ts']);
  store.mergePlan('chat-1', [
    { text: 'inspect failure', completed: true },
    { text: 'run regression tests', completed: false },
  ]);

  const text = store.toReinjectionText('chat-1') ?? '';
  assert.match(text, /\/repo\/src\/a\.ts/);
  assert.match(text, /\[done\] inspect failure/);
  assert.match(text, /\[todo\] run regression tests/);
});

test('SessionStateStore evicts least-recently-used sessions beyond maxSessions', () => {
  const store = new SessionStateStore(3);
  store.mergeFromUserGoal('chat-1', 'Goal 1');
  store.mergeFromUserGoal('chat-2', 'Goal 2');
  store.mergeFromUserGoal('chat-3', 'Goal 3');

  // Read chat-1 to refresh its recency so chat-2 is evicted next
  assert.equal(store.get('chat-1').userGoal, 'Goal 1');

  store.mergeFromUserGoal('chat-4', 'Goal 4');

  assert.equal(store.get('chat-2').userGoal, undefined);
  assert.equal(store.toReinjectionText('chat-2'), undefined);
  assert.equal(store.get('chat-1').userGoal, 'Goal 1');
  assert.equal(store.get('chat-3').userGoal, 'Goal 3');
  assert.equal(store.get('chat-4').userGoal, 'Goal 4');
});

test('isTrivialContinuationPrompt distinguishes short continuation nudges from substantive prompts (#4832)', () => {
  for (const prompt of [
    '继续',
    '繼續',
    'Continuar',
    'Продолжить',
    'متابعة',
    '继续。',
    '继续！',
    '继续...',
    '请继续',
    '好的，继续',
    '继续写',
    '继续输出',
    '接着',
    '接着说',
    'continue',
    'Continue.',
    'Please continue!',
    'ok, go on',
    'keep going',
    'more',
    'next',
    'go ahead',
  ]) {
    assert.equal(isTrivialContinuationPrompt(prompt), true, `expected trivial continuation: ${prompt}`);
  }

  for (const prompt of [
    '帮我写一篇详细的系统架构设计文档',
    '继续写第3章：补充 Redis 哨兵切换流程与故障演练方案',
    '继续检查磁盘剩余空间',
    'Continuar con otro servidor',
    'Continue implementing the OAuth2 PKCE token refresh flow',
    'next check /var/log/nginx/error.log on prod-1',
    '',
    '   ',
  ]) {
    assert.equal(isTrivialContinuationPrompt(prompt), false, `expected substantive prompt: ${prompt}`);
  }
});

test('SessionStateStore.mergeFromUserGoal preserves original goal across short continuation prompts (#4832)', () => {
  const store = new SessionStateStore();
  store.mergeFromUserGoal('chat-empty', '继续');
  assert.equal(store.get('chat-empty').userGoal, undefined);

  store.mergeFromUserGoal('chat-1', '帮我写一份完整的 Kubernetes 排障指南');
  store.mergeFromUserGoal('chat-1', '继续');
  store.mergeFromUserGoal('chat-1', '继续输出。');
  store.mergeFromUserGoal('chat-1', 'continue');
  store.mergeFromUserGoal('chat-1', 'go on!');
  assert.equal(store.get('chat-1').userGoal, '帮我写一份完整的 Kubernetes 排障指南');

  store.mergeFromUserGoal('chat-1', '现在改写一份 Redis 集群迁移方案');
  assert.equal(store.get('chat-1').userGoal, '现在改写一份 Redis 集群迁移方案');
});
