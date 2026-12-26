import { useEffect, useMemo, useState } from 'react';
import { resolveContextWindow } from '../../domain/aiContextWindow';
import type { ProviderConfig } from '../../infrastructure/ai/types';
import type { AgentEvent, CompactionTrace, ContextPrepareTrigger } from '../../infrastructure/ai/harness/types';
import { globalTraceStore } from '../../infrastructure/ai/harness/traceStore';
import { getAgentRuntime } from '../../infrastructure/ai/harness/globalAgentRuntime';
import { CATTY_COMPACTION_STATUS_KEYS } from '../../infrastructure/ai/harness/compactionStatusKeys';

export interface ActiveCompactionUi {
  sessionId: string;
  trigger: ContextPrepareTrigger;
  phase?: 'running' | 'completed';
  estimatedTokensBefore?: number;
  estimatedTokensAfter?: number;
}

export interface AgentContextUsage {
  sessionId: string;
  usedTokens: number;
  contextWindow: number;
}

function statusKeyForTrigger(trigger: ContextPrepareTrigger): string {
  switch (trigger) {
    case 'step':
      return CATTY_COMPACTION_STATUS_KEYS.step;
    case 'context-retry':
    case '413-retry':
      return CATTY_COMPACTION_STATUS_KEYS.retry;
    default:
      return CATTY_COMPACTION_STATUS_KEYS.preTurn;
  }
}

export function shouldSurfaceCompletedCompaction(trace: CompactionTrace): boolean {
  return trace.didLlmSummarize
    || trace.did413Fallback
    || trace.compressedMessageCount > 0
    || (trace.trigger === 'step' && trace.estimatedTokensBefore > trace.estimatedTokensAfter);
}

function formatCompactionTokensK(tokens: number): string {
  const value = Math.max(0.1, tokens / 1000);
  return value >= 10 ? String(Math.round(value)) : value.toFixed(1).replace(/\.0$/, '');
}

export function useAgentCompactionUi(sessionId: string | null): ActiveCompactionUi | null {
  const [active, setActive] = useState<ActiveCompactionUi | null>(null);

  useEffect(() => {
    if (!sessionId) {
      setActive(null);
      return;
    }

    let current: ActiveCompactionUi | null = null;
    const update = (event: AgentEvent) => {
      if ((event.chatSessionId ?? event.sessionId) !== sessionId) return;
      switch (event.type) {
        case 'turn_start':
          current = null;
          break;
        case 'compaction_start':
          current = { sessionId, trigger: event.trigger, phase: 'running' };
          break;
        case 'compaction':
          current = shouldSurfaceCompletedCompaction(event.trace) ? {
            sessionId,
            trigger: event.trace.trigger,
            phase: 'completed',
            estimatedTokensBefore: event.trace.estimatedTokensBefore,
            estimatedTokensAfter: event.trace.estimatedTokensAfter,
          } : null;
          break;
        case 'turn_end':
          if (current?.phase === 'running') current = null;
          break;
      }
    };

    // 切回会话时复用有界的事件记录，避免为每个后台会话另存一份状态。
    globalTraceStore.getEvents(sessionId).forEach(update);
    setActive(current);
    return getAgentRuntime().subscribe(event => {
      const previous = current;
      update(event);
      if (previous !== current) setActive(current);
    });
  }, [sessionId]);

  return active?.sessionId === sessionId ? active : null;
}

export function compactionStatusText(
  trigger: ContextPrepareTrigger,
  translate: (key: string, params?: Record<string, string | number>) => string,
): string {
  return translate(statusKeyForTrigger(trigger));
}

export function formatCompactionUiText(
  compaction: ActiveCompactionUi,
  translate: (key: string, params?: Record<string, string | number>) => string,
): string {
  if (compaction.phase !== 'completed') {
    return compactionStatusText(compaction.trigger, translate);
  }
  const before = compaction.estimatedTokensBefore;
  const after = compaction.estimatedTokensAfter;
  if (
    typeof before === 'number' && Number.isFinite(before) && before > 0
    && typeof after === 'number' && Number.isFinite(after) && after >= 0
    && before > after
  ) {
    const beforeLabel = formatCompactionTokensK(before);
    const afterLabel = formatCompactionTokensK(after);
    if (beforeLabel !== afterLabel) {
      return translate('ai.chat.compactionBanner', {
        before: beforeLabel,
        after: afterLabel,
      });
    }
  }
  return translate('ai.chat.contextCompacted');
}

export function resolveCompactionStatusText(
  statusText: string | undefined,
  translate: (key: string) => string,
): string | undefined {
  if (!statusText) return undefined;
  if (statusText.startsWith('ai.')) return translate(statusText);
  return statusText;
}

export function useAgentContextUsage(
  sessionId: string | null | undefined,
  provider: ProviderConfig | null | undefined,
  modelId: string,
): AgentContextUsage | null {
  const providerConfigId = provider?.id;
  const providerId = provider?.providerId;
  const contextWindow = resolveContextWindow({ provider, modelId });
  // A new selection invalidates the old reading immediately, even on A -> B -> A.
  // Discovering a limit or changing the cap only changes the denominator.
  const selection = useMemo(
    () => ({ sessionId, providerConfigId, providerId, modelId }),
    [sessionId, providerConfigId, providerId, modelId],
  );
  const [reading, setReading] = useState<{ selection: typeof selection; usedTokens: number } | null>(null);

  useEffect(() => {
    const { sessionId, providerConfigId, providerId, modelId } = selection;
    setReading(null);
    if (!sessionId || !providerConfigId || !modelId) return;
    // Remember only the difference between measured and locally estimated
    // input. Reapplying it to later estimates counts both additions and trims.
    let inputCorrection: number | undefined;
    return getAgentRuntime().subscribe((event) => {
      const eventSessionId = event.chatSessionId ?? event.sessionId;
      if (eventSessionId !== sessionId || event.backend !== 'catty' || event.type !== 'context_snapshot') return;
      const snapshot = event.snapshot;
      // A full preflight estimate can differ greatly from the measured input.
      // Keep the last completed step visible through streaming, retries and aborts.
      if (snapshot.pending || (snapshot.estimatedInputTokens == null && snapshot.reportedInputTokens == null)) return;
      if (
        (snapshot.providerConfigId != null && snapshot.providerConfigId !== providerConfigId)
        || (snapshot.providerId != null && snapshot.providerId !== providerId)
        || (snapshot.modelId != null && snapshot.modelId !== modelId)
      ) return;
      const reported = snapshot.reportedInputTokens;
      const raw = snapshot.rawInputEstimate;
      let inputTokens = snapshot.estimatedInputTokens;
      if (reported != null && Number.isSafeInteger(reported) && reported > 0) {
        inputTokens = reported;
        inputCorrection = raw != null && Number.isSafeInteger(raw) ? reported - raw : undefined;
      } else if (raw != null && Number.isSafeInteger(raw) && inputCorrection != null) {
        inputTokens = Math.max(0, raw + inputCorrection);
      } else if (snapshot.stepNumber == null) {
        // Manual compaction replaces the history without a new model receipt.
        inputCorrection = undefined;
      }
      if (inputTokens == null || !Number.isSafeInteger(inputTokens) || inputTokens < 0) return;
      const delta = snapshot.contextDeltaTokens ?? 0;
      const usedTokens = inputTokens + (Number.isSafeInteger(delta) && delta > 0 ? delta : 0);
      if (!Number.isSafeInteger(usedTokens)) return;
      setReading({ selection, usedTokens });
    });
  }, [selection]);

  return useMemo(() => {
    if (!sessionId || reading?.selection !== selection) return null;
    return { sessionId, usedTokens: reading.usedTokens, contextWindow };
  }, [sessionId, reading, selection, contextWindow]);
}
