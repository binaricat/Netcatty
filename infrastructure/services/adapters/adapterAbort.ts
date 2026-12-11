/**
 * Shared timeout and AbortSignal helpers for cloud sync adapters.
 *
 * Ensures every sync transport (S3, WebDAV, Google Drive, OneDrive, GitHub)
 * honors user-initiated cancellation and bounded request timeouts instead of
 * hanging indefinitely in SYNCING state.
 */

import { netcattyBridge } from '../netcattyBridge';

export const SYNC_METADATA_TIMEOUT_MS = 30_000;
export const SYNC_TRANSFER_TIMEOUT_MS = 120_000;

export interface AdapterRequestOptions {
  signal?: AbortSignal;
  timeoutMs?: number;
}

export function createSyncCancelledError(message = 'Sync cancelled by user'): Error {
  const err = new Error(message) as Error & { code?: string };
  err.name = 'AbortError';
  err.code = 'SYNC_CANCELLED';
  return err;
}

export function isSyncCancelledError(error: unknown): boolean {
  if (!error) return false;
  if (typeof error === 'object') {
    const e = error as { code?: unknown; name?: unknown; message?: unknown; cause?: unknown };
    if (e.code === 'SYNC_CANCELLED') return true;
    if (typeof e.message === 'string' && /sync cancelled by user/i.test(e.message)) return true;
    if (e.name === 'AbortError' && typeof e.message === 'string' && !/timed out/i.test(e.message)) {
      return true;
    }
    if (e.cause && e.cause !== error && isSyncCancelledError(e.cause)) return true;
  }
  if (typeof error === 'string' && /sync cancelled by user/i.test(error)) return true;
  return false;
}

export function createSyncTimeoutError(
  provider: string,
  operation: string,
  timeoutMs: number,
): Error {
  const seconds = Math.max(1, Math.round(timeoutMs / 1000));
  const err = new Error(`${provider} ${operation} timed out after ${seconds}s`) as Error & {
    code?: string;
  };
  err.code = 'SYNC_TIMEOUT';
  return err;
}

const BRIDGE_CLIENT_NAMESPACE =
  typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
    ? crypto.randomUUID()
    : `${Math.random().toString(36).slice(2)}-${Math.random().toString(36).slice(2)}`;
let nextBridgeRequestSeq = 0;

function generateCloudSyncRequestId(): string {
  nextBridgeRequestSeq += 1;
  return `cs-${BRIDGE_CLIENT_NAMESPACE}-${Date.now()}-${nextBridgeRequestSeq}`;
}

/**
 * Execute an Electron main-process cloud sync bridge call with AbortSignal
 * propagation. When `signal` aborts, immediately notifies main process via
 * `cloudSyncCancel(requestId)` so the underlying S3/WebDAV socket is aborted.
 */
export async function runBridgeCallWithSignal<T>(
  options: AdapterRequestOptions | undefined,
  call: (bridgeOptions: { requestId: string; timeoutMs?: number }) => Promise<T>,
): Promise<T> {
  const signal = options?.signal;
  if (signal?.aborted) {
    throw createSyncCancelledError();
  }

  const requestId = generateCloudSyncRequestId();
  const bridgeOptions: { requestId: string; timeoutMs?: number } = {
    requestId,
    ...(options?.timeoutMs ? { timeoutMs: options.timeoutMs } : {}),
  };

  let onAbort: (() => void) | null = null;
  if (signal) {
    onAbort = () => {
      try {
        void netcattyBridge.get()?.cloudSyncCancel?.(requestId);
      } catch {
        // Best-effort cancellation notification.
      }
    };
    signal.addEventListener('abort', onAbort, { once: true });
  }

  try {
    return await call(bridgeOptions);
  } catch (error) {
    if (signal?.aborted || isSyncCancelledError(error)) {
      throw createSyncCancelledError();
    }
    throw error;
  } finally {
    if (signal && onAbort) {
      signal.removeEventListener('abort', onAbort);
    }
  }
}

/**
 * Race an arbitrary async operation (e.g., an IPC bridge call that doesn't
 * natively accept an AbortSignal) against a hard timeout and caller AbortSignal.
 */
export async function raceWithTimeoutAndSignal<T>(
  promise: Promise<T>,
  opts: {
    signal?: AbortSignal;
    timeoutMs: number;
    provider: string;
    operation: string;
  },
): Promise<T> {
  const { signal, timeoutMs, provider, operation } = opts;
  if (signal?.aborted) {
    throw createSyncCancelledError();
  }

  let timer: ReturnType<typeof setTimeout> | null = null;
  let onAbort: (() => void) | null = null;

  const guardPromise = new Promise<never>((_, reject) => {
    if (signal) {
      onAbort = () => reject(createSyncCancelledError());
      signal.addEventListener('abort', onAbort, { once: true });
    }
    if (timeoutMs > 0) {
      timer = setTimeout(() => {
        reject(createSyncTimeoutError(provider, operation, timeoutMs));
      }, timeoutMs);
    }
  });

  try {
    return await Promise.race([promise, guardPromise]);
  } finally {
    if (timer) clearTimeout(timer);
    if (signal && onAbort) {
      signal.removeEventListener('abort', onAbort);
    }
  }
}

/**
 * Execute `fetch` AND consume its response body inside the same timeout and
 * AbortSignal scope. Keeps both timeout and caller-abort active if the server
 * returns headers quickly but stalls while streaming the response body.
 */
export async function runFetchWithTimeoutAndSignal<T>(
  url: string,
  init: RequestInit,
  opts: {
    signal?: AbortSignal;
    timeoutMs: number;
    provider: string;
    operation: string;
  },
  consume: (response: Response) => Promise<T>,
): Promise<T> {
  const { signal, timeoutMs, provider, operation } = opts;
  if (signal?.aborted) {
    throw createSyncCancelledError();
  }

  const controller = new AbortController();
  let timedOut = false;
  let cancelled = false;

  const onCallerAbort = () => {
    cancelled = true;
    controller.abort(createSyncCancelledError());
  };

  if (signal) {
    signal.addEventListener('abort', onCallerAbort, { once: true });
  }

  const timer = setTimeout(() => {
    if (!controller.signal.aborted) {
      timedOut = true;
      controller.abort(createSyncTimeoutError(provider, operation, timeoutMs));
    }
  }, timeoutMs);

  try {
    const response = await fetch(url, { ...init, signal: controller.signal });
    return await consume(response);
  } catch (error) {
    if (cancelled || signal?.aborted) {
      throw createSyncCancelledError();
    }
    if (timedOut) {
      throw createSyncTimeoutError(provider, operation, timeoutMs);
    }
    throw error;
  } finally {
    clearTimeout(timer);
    if (signal) {
      signal.removeEventListener('abort', onCallerAbort);
    }
  }
}

/**
 * Wrapper around `fetch` that enforces both a hard timeout and caller
 * AbortSignal cancellation.
 */
export async function fetchWithTimeoutAndSignal(
  url: string,
  init: RequestInit,
  opts: {
    signal?: AbortSignal;
    timeoutMs: number;
    provider: string;
    operation: string;
  },
): Promise<Response> {
  const { signal, timeoutMs, provider, operation } = opts;
  if (signal?.aborted) {
    throw createSyncCancelledError();
  }

  const controller = new AbortController();
  let timedOut = false;
  let cancelled = false;

  const onCallerAbort = () => {
    cancelled = true;
    controller.abort(createSyncCancelledError());
  };

  if (signal) {
    signal.addEventListener('abort', onCallerAbort, { once: true });
  }

  const timer = setTimeout(() => {
    if (!controller.signal.aborted) {
      timedOut = true;
      controller.abort(createSyncTimeoutError(provider, operation, timeoutMs));
    }
  }, timeoutMs);

  try {
    return await fetch(url, { ...init, signal: controller.signal });
  } catch (error) {
    if (cancelled || signal?.aborted) {
      throw createSyncCancelledError();
    }
    if (timedOut) {
      throw createSyncTimeoutError(provider, operation, timeoutMs);
    }
    throw error;
  } finally {
    clearTimeout(timer);
    if (signal) {
      signal.removeEventListener('abort', onCallerAbort);
    }
  }
}
