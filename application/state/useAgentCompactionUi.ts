import { useEffect, useMemo, useState } from 'react';
import { resolveContextWindowWithSource } from '../../infrastructure/ai/contextCompaction';
import type { ProviderConfig } from '../../infrastructure/ai/types';
import type { ContextPrepareTrigger } from '../../infrastructure/ai/harness/types';
import { getAgentRuntime } from '../../infrastructure/ai/harness/globalAgentRuntime';
import { CATTY_COMPACTION_STATUS_KEYS } from '../../infrastructure/ai/harness/compactionStatusKeys';

export interface ActiveCompactionUi {
  sessionId: string;
  trigger: ContextPrepareTrigger;
}

export interface AgentContextUsage {
  sessionId: string;
  inputTokens: number;
  contextWindow: number;
  estimated: boolean;
  assumedWindow?: boolean;
}

function statusKeyForTrigger(trigger: ContextPrepareTrigger): string {
  switch (trigger) {
    case 'step':
      return CATTY_COMPACTION_STATUS_KEYS.step;
    case '413-retry':
      return CATTY_COMPACTION_STATUS_KEYS.retry;
    default:
      return CATTY_COMPACTION_STATUS_KEYS.preTurn;
  }
}

export function useAgentCompactionUi(): ActiveCompactionUi | null {
  const [active, setActive] = useState<ActiveCompactionUi | null>(null);

  useEffect(() => {
    const unsubscribe = getAgentRuntime().subscribe((event) => {
      const sessionId = event.chatSessionId ?? event.sessionId;
      if (event.type === 'compaction_start') {
        setActive({ sessionId, trigger: event.trigger });
        return;
      }
      if (event.type === 'compaction' || event.type === 'turn_end') {
        setActive((prev) => (prev?.sessionId === sessionId ? null : prev));
      }
    });
    return unsubscribe;
  }, []);

  return active;
}

export function compactionStatusText(
  trigger: ContextPrepareTrigger,
  translate: (key: string, params?: Record<string, string | number>) => string,
): string {
  return translate(statusKeyForTrigger(trigger));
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
  const { contextWindow, source } = resolveContextWindowWithSource({ provider, modelId });
  // A new selection invalidates the old reading immediately, even on A -> B -> A.
  const selection = useMemo(
    () => ({ sessionId, providerConfigId, providerId, modelId, contextWindow, source }),
    [sessionId, providerConfigId, providerId, modelId, contextWindow, source],
  );
  const [reading, setReading] = useState<{ selection: typeof selection; usage: AgentContextUsage } | null>(null);

  useEffect(() => {
    const { sessionId, providerConfigId, providerId, modelId, contextWindow, source } = selection;
    setReading(null);
    if (!sessionId || !providerConfigId || !modelId) return;
    return getAgentRuntime().subscribe((event) => {
      const eventSessionId = event.chatSessionId ?? event.sessionId;
      if (eventSessionId !== sessionId || event.backend !== 'catty' || event.type !== 'context_snapshot') return;
      const snapshot = event.snapshot as typeof event.snapshot & {
        reportedInputTokens?: number;
        contextWindowSource?: 'manual' | 'discovered' | 'default';
        providerConfigId?: string;
      };
      if (
        (snapshot.contextWindow != null && snapshot.contextWindow !== contextWindow)
        || (snapshot.contextWindowSource != null && snapshot.contextWindowSource !== source)
        || (snapshot.providerConfigId != null && snapshot.providerConfigId !== providerConfigId)
        || (snapshot.providerId != null && snapshot.providerId !== providerId)
        || (snapshot.modelId != null && snapshot.modelId !== modelId)
      ) return;
      const reported = snapshot.reportedInputTokens;
      const estimated = reported == null || !Number.isSafeInteger(reported) || reported < 0;
      const inputTokens = estimated ? snapshot.estimatedInputTokens : reported;
      if (inputTokens == null || !Number.isSafeInteger(inputTokens) || inputTokens < 0) return;
      setReading({
        selection,
        usage: { sessionId, inputTokens, contextWindow, estimated, assumedWindow: source === 'default' },
      });
    });
  }, [selection]);

  return reading?.selection === selection ? reading.usage : null;
}
