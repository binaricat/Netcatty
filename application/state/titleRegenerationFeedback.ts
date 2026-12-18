import type { RegenerateSessionTitleResult } from './useAIState';
import type { ObserveTitleModel, TitleDiagnosticEvent, TitleModelObservation } from '../../domain/titleDiagnostics';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';

type EventWithoutBatch<T = TitleDiagnosticEvent> = T extends TitleDiagnosticEvent ? Omit<T, 'batchId'> : never;

export function recordTitleDiagnostic(event: TitleDiagnosticEvent) {
  return netcattyBridge.get()?.aiRecordTitleDiagnostic?.(event);
}

type FailureReason = 'rateLimited' | 'timedOut' | 'authentication' | 'emptyResponse' | 'requestFailed';
type SkipReason = 'missing' | 'changed' | 'cancelled' | 'noModel' | 'empty' | 'busy' | 'protected';

type TitleRegenerationOutcome =
  | { state: 'updated' | 'unchanged' }
  | { state: 'skipped'; reason: SkipReason }
  | { state: 'failed'; reason: FailureReason };

export type TitleRegenerationProgress = { state: 'queued' | 'running' } | TitleRegenerationOutcome;

export function getTitleRequestStatus(error: unknown): number | undefined {
  if (!error || typeof error !== 'object') return undefined;
  const value = error as { statusCode?: unknown; cause?: { statusCode?: unknown } };
  const code = value.statusCode ?? value.cause?.statusCode;
  return typeof code === 'number' && Number.isInteger(code) && code >= 400 && code <= 599 ? code : undefined;
}

function failureReason(error: string, statusCode?: number): FailureReason {
  if (statusCode === 429 || /\b429\b|rate.?limit|too many requests/i.test(error)) return 'rateLimited';
  if (statusCode === 408 || statusCode === 504 || /timeout|timed out|deadline exceeded/i.test(error)) return 'timedOut';
  if (statusCode === 401 || statusCode === 403 || /\b(?:401|403)\b|unauthorized|invalid api key/i.test(error)) return 'authentication';
  if (error === 'Model returned an empty title') return 'emptyResponse';
  return 'requestFailed';
}

function classifyResult(result: RegenerateSessionTitleResult | void): TitleRegenerationOutcome {
  if (!result) return { state: 'failed', reason: 'requestFailed' };
  switch (result.status) {
    case 'updated': case 'unchanged': return { state: result.status };
    case 'changed': case 'empty': case 'busy': case 'cancelled': case 'protected': return { state: 'skipped', reason: result.status };
    case 'no-model': return { state: 'skipped', reason: 'noModel' };
    case 'error': return { state: 'failed', reason: failureReason(result.error, result.statusCode) };
    default: return { state: 'failed', reason: 'requestFailed' };
  }
}

export async function runTitleRegeneration(
  ids: readonly string[],
  titles: ReadonlyMap<string, string>,
  run: (id: string, expectedTitle: string, observe: ObserveTitleModel) => void | Promise<RegenerateSessionTitleResult | void>,
  publish: (id: string, progress: TitleRegenerationProgress) => void,
  record?: (event: TitleDiagnosticEvent) => void | Promise<unknown>,
): Promise<void> {
  const uniqueIds = [...new Set(ids)];
  const concurrency = Math.min(uniqueIds.length, 2);
  const batchId = record ? globalThis.crypto?.randomUUID?.() : undefined;
  const started = performance.now();
  const log = (event: EventWithoutBatch) => {
    if (!batchId || !record) return;
    try {
      void Promise.resolve(record({ ...event, batchId })).catch(() => {});
    } catch {
      // Diagnostics must never change the queue's behavior.
    }
  };
  log({ event: 'batch-start', total: uniqueIds.length, concurrency });
  let next = 0;
  let active = 0;
  const worker = async () => {
    while (next < uniqueIds.length) {
      const id = uniqueIds[next++];
      const index = next;
      const expected = titles.get(id);
      if (expected === undefined) {
        publish(id, { state: 'skipped', reason: 'missing' });
        log({ event: 'item-result', index, active, durationMs: 0, state: 'skipped', reason: 'missing' });
        continue;
      }
      publish(id, { state: 'running' });
      const itemStarted = performance.now();
      log({ event: 'item-start', index, active: ++active });
      let result: TitleRegenerationOutcome;
      let statusCode: number | undefined;
      let observation: Partial<TitleModelObservation> = {};
      try {
        const outcome = await run(id, expected, value => {
          observation = value.phase === 'model' ? value : { ...observation, ...value };
        });
        statusCode = outcome && outcome.status === 'error' ? outcome.statusCode : undefined;
        result = classifyResult(outcome);
      } catch (error) {
        statusCode = getTitleRequestStatus(error);
        result = { state: 'failed', reason: failureReason(error instanceof Error ? error.message : '', statusCode) };
      }
      log({ event: 'item-result', index, active: --active, durationMs: Math.round(performance.now() - itemStarted), ...observation, ...result, statusCode });
      publish(id, result);
    }
  };
  await Promise.all(Array.from({ length: concurrency }, worker));
  log({ event: 'batch-end', total: uniqueIds.length, durationMs: Math.round(performance.now() - started) });
}

export function summarizeTitleRegeneration(rows: ReadonlyMap<string, TitleRegenerationProgress>) {
  const summary = { total: rows.size, done: 0, updated: 0, unchanged: 0, skipped: 0, failed: 0 };
  for (const { state } of rows.values()) {
    if (state === 'queued' || state === 'running') continue;
    summary.done++;
    summary[state]++;
  }
  return summary;
}

// The history manager can be opened from any sidebar in this renderer. Keep
// one bounded batch here so a detached/unmounted panel cannot lose outcomes.
export function createTitleRegenerationStore() {
  let progress: ReadonlyMap<string, TitleRegenerationProgress> = new Map();
  let running = false;
  const listeners = new Set<() => void>();
  const publish = (next: ReadonlyMap<string, TitleRegenerationProgress>) => {
    progress = next;
    for (const listener of listeners) listener();
  };
  return {
    getSnapshot: () => progress,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    async start(
      sessionIds: readonly string[],
      titles: Parameters<typeof runTitleRegeneration>[1],
      run: Parameters<typeof runTitleRegeneration>[2],
      record?: Parameters<typeof runTitleRegeneration>[4],
    ) {
      if (running || sessionIds.length === 0) return;
      const ids = [...new Set(sessionIds)];
      running = true;
      try {
        publish(new Map(ids.map(id => [id, { state: 'queued' }])));
        await runTitleRegeneration(ids, titles, run, (id, outcome) => {
          publish(new Map(progress).set(id, outcome));
        }, record);
      } finally {
        running = false;
      }
    },
  };
}

export const titleRegenerationStore = createTitleRegenerationStore();
