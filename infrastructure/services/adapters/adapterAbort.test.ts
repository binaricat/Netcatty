import assert from 'node:assert/strict';
import test from 'node:test';

import {
  createSyncCancelledError,
  fetchWithTimeoutAndSignal,
  isSyncCancelledError,
  raceWithTimeoutAndSignal,
  runFetchWithTimeoutAndSignal,
} from './adapterAbort';

test('isSyncCancelledError distinguishes cancellation from timeouts and generic errors', () => {
  assert.equal(isSyncCancelledError(createSyncCancelledError()), true);
  assert.equal(isSyncCancelledError(new Error('Sync cancelled by user')), true);
  assert.equal(isSyncCancelledError(new Error('S3 upload timed out after 120s')), false);
  assert.equal(isSyncCancelledError(new Error('Network error')), false);
});

test('raceWithTimeoutAndSignal rejects with SYNC_TIMEOUT when operation hangs', async () => {
  const never = new Promise<string>(() => {});
  await assert.rejects(
    () =>
      raceWithTimeoutAndSignal(never, {
        timeoutMs: 40,
        provider: 'Google Drive',
        operation: 'download',
      }),
    (err: Error & { code?: string }) => {
      assert.equal(err.code, 'SYNC_TIMEOUT');
      assert.match(err.message, /Google Drive download timed out/i);
      return true;
    },
  );
});

test('raceWithTimeoutAndSignal rejects immediately with SYNC_CANCELLED on signal abort', async () => {
  const ac = new AbortController();
  const never = new Promise<string>(() => {});
  setTimeout(() => ac.abort(), 20);
  await assert.rejects(
    () =>
      raceWithTimeoutAndSignal(never, {
        signal: ac.signal,
        timeoutMs: 10_000,
        provider: 'OneDrive',
        operation: 'upload',
      }),
    (err: Error & { code?: string }) => {
      assert.equal(err.code, 'SYNC_CANCELLED');
      assert.equal(isSyncCancelledError(err), true);
      return true;
    },
  );
});

test('fetchWithTimeoutAndSignal aborts hung fetch on timeout and on caller abort', async () => {
  const originalFetch = globalThis.fetch;
  try {
    globalThis.fetch = ((_url: unknown, init?: RequestInit) =>
      new Promise<Response>((_resolve, reject) => {
        init?.signal?.addEventListener('abort', () => {
          const err = new Error('aborted');
          err.name = 'AbortError';
          reject(err);
        });
      })) as typeof fetch;

    await assert.rejects(
      () =>
        fetchWithTimeoutAndSignal(
          'https://example.test/file',
          { method: 'GET' },
          { timeoutMs: 40, provider: 'Google Drive', operation: 'download' },
        ),
      (err: Error & { code?: string }) => {
        assert.equal(err.code, 'SYNC_TIMEOUT');
        return true;
      },
    );

    const ac = new AbortController();
    setTimeout(() => ac.abort(), 20);
    await assert.rejects(
      () =>
        fetchWithTimeoutAndSignal(
          'https://example.test/file',
          { method: 'PUT' },
          { signal: ac.signal, timeoutMs: 10_000, provider: 'OneDrive', operation: 'upload' },
        ),
      (err: Error & { code?: string }) => {
        assert.equal(err.code, 'SYNC_CANCELLED');
        return true;
      },
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});

test('runFetchWithTimeoutAndSignal keeps abort and timeout active while streaming response body', async () => {
  const originalFetch = globalThis.fetch;
  try {
    globalThis.fetch = (async (_url: unknown, init?: RequestInit) => {
      // Resolve headers immediately, then stall while reading response.json().
      return {
        ok: true,
        status: 200,
        json: () =>
          new Promise((_resolve, reject) => {
            init?.signal?.addEventListener('abort', () => {
              const err = new Error('body aborted');
              err.name = 'AbortError';
              reject(err);
            });
          }),
      } as unknown as Response;
    }) as typeof fetch;

    await assert.rejects(
      () =>
        runFetchWithTimeoutAndSignal(
          'https://example.test/gist',
          { method: 'GET' },
          { timeoutMs: 40, provider: 'GitHub', operation: 'download' },
          (res) => res.json(),
        ),
      (err: Error & { code?: string }) => {
        assert.equal(err.code, 'SYNC_TIMEOUT');
        return true;
      },
    );

    const ac = new AbortController();
    setTimeout(() => ac.abort(), 20);
    await assert.rejects(
      () =>
        runFetchWithTimeoutAndSignal(
          'https://example.test/gist',
          { method: 'GET' },
          { signal: ac.signal, timeoutMs: 10_000, provider: 'GitHub', operation: 'download' },
          (res) => res.json(),
        ),
      (err: Error & { code?: string }) => {
        assert.equal(err.code, 'SYNC_CANCELLED');
        return true;
      },
    );
  } finally {
    globalThis.fetch = originalFetch;
  }
});
