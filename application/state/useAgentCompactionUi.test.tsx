import assert from 'node:assert/strict';
import test, { mock } from 'node:test';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

import type { AgentEvent } from '../../infrastructure/ai/harness/types';
import type { ProviderConfig } from '../../infrastructure/ai/types';
import { globalAgentRuntime } from '../../infrastructure/ai/harness/globalAgentRuntime';
import { useAgentContextUsage } from './useAgentCompactionUi';

const testGlobal = globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean };
const previousActEnvironment = testGlobal.IS_REACT_ACT_ENVIRONMENT;
testGlobal.IS_REACT_ACT_ENVIRONMENT = true;
test.after(() => {
  testGlobal.IS_REACT_ACT_ENVIRONMENT = previousActEnvironment;
});

const defaultProvider: ProviderConfig = {
  id: 'provider-config-a',
  providerId: 'openai',
  name: 'Provider A',
  enabled: true,
};

function makeContextSnapshot(input: {
  sessionId: string;
  provider: ProviderConfig;
  modelId: string;
  estimatedInputTokens: number;
  reportedInputTokens?: number;
  backend?: 'catty' | 'external-sdk';
  contextWindow?: number;
  contextWindowSource?: 'manual' | 'discovered' | 'default';
  providerConfigId?: string;
}): AgentEvent {
  return {
    id: `snapshot-${input.sessionId}-${input.modelId}`,
    type: 'context_snapshot',
    sessionId: input.sessionId,
    chatSessionId: input.sessionId,
    backend: input.backend ?? 'catty',
    timestamp: Date.now(),
    snapshot: {
      version: 2,
      audience: 'sidebar',
      providerId: input.provider.providerId,
      modelId: input.modelId,
      permissionMode: 'confirm',
      scopeType: 'global',
      toolNames: [],
      selectedSkillSlugs: [],
      systemPromptChars: 0,
      systemPromptHash: '',
      injections: [],
      webSearchEnabled: false,
      hostSessionIds: [],
      estimatedInputTokens: input.estimatedInputTokens,
      ...(input.contextWindow == null ? {} : { contextWindow: input.contextWindow }),
      ...(input.reportedInputTokens == null ? {} : { reportedInputTokens: input.reportedInputTokens }),
      ...(input.contextWindowSource == null ? {} : { contextWindowSource: input.contextWindowSource }),
      ...(input.providerConfigId == null ? {} : { providerConfigId: input.providerConfigId }),
      builtAt: Date.now(),
    },
  } as unknown as AgentEvent;
}

test('context usage prefers a matching provider receipt and accepts older snapshots', async () => {
  const listeners: Array<(event: AgentEvent) => void> = [];
  const subscribe = mock.method(globalAgentRuntime, 'subscribe', listener => {
    listeners.push(listener);
    return () => {};
  });
  const providers = [defaultProvider, { ...defaultProvider, id: 'provider-config-b' }];
  let sessionId: string | null = 'session-a';
  let provider = providers[0];
  let modelId = 'model-a';
  let observed: ReturnType<typeof useAgentContextUsage> = null;
  const Probe = () => {
    observed = useAgentContextUsage(sessionId, provider, modelId);
    return null;
  };
  let renderer: ReactTestRenderer | undefined;

  try {
    await act(async () => { renderer = create(<Probe />); });
    assert.equal(observed, null);

    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a',
        provider: providers[0],
        modelId: 'model-a',
        estimatedInputTokens: 120,
        reportedInputTokens: 80,
        contextWindow: 128_000,
        contextWindowSource: 'default',
        providerConfigId: providers[0].id,
      }));
    });
    assert.deepEqual(observed, {
      sessionId: 'session-a',
      inputTokens: 80,
      contextWindow: 128_000,
      estimated: false,
      assumedWindow: true,
    });

    // Legacy snapshots can still update estimates when their model/window match.
    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a',
        provider: providers[0],
        modelId: 'model-a',
        estimatedInputTokens: 140,
        contextWindow: 128_000,
      }));
    });
    assert.equal(observed?.inputTokens, 140);
    assert.equal(observed?.estimated, true);
    assert.equal(observed?.assumedWindow, true);

    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a',
        provider: providers[0],
        modelId: 'model-a',
        estimatedInputTokens: 150,
        reportedInputTokens: -1,
        contextWindow: 128_000,
      }));
    });
    assert.equal(observed?.inputTokens, 150);
    assert.equal(observed?.estimated, true);

    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a',
        provider: providers[0],
        modelId: 'model-a',
        estimatedInputTokens: 160,
        reportedInputTokens: 0,
        contextWindow: 128_000,
      }));
    });
    assert.equal(observed?.inputTokens, 160);
    assert.equal(observed?.estimated, true);
  } finally {
    await act(async () => { renderer?.unmount(); });
    subscribe.mock.restore();
  }
});

test('context usage clears on selection changes and ignores stale and external snapshots', async () => {
  const listeners: Array<(event: AgentEvent) => void> = [];
  const subscribe = mock.method(globalAgentRuntime, 'subscribe', listener => {
    listeners.push(listener);
    return () => {};
  });
  const providerA = { ...defaultProvider, contextWindow: 16_000 };
  const providerB = { ...defaultProvider, id: 'provider-config-b', contextWindow: 32_000 };
  let sessionId: string | null = 'session-a';
  let provider = providerA;
  let modelId = 'model-a';
  let observed: ReturnType<typeof useAgentContextUsage> = null;
  const Probe = () => {
    observed = useAgentContextUsage(sessionId, provider, modelId);
    return null;
  };
  let renderer: ReactTestRenderer | undefined;

  try {
    await act(async () => { renderer = create(<Probe />); });
    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a', provider: providerA, modelId: 'model-a',
        estimatedInputTokens: 800, contextWindow: 16_000,
        contextWindowSource: 'manual', providerConfigId: providerA.id,
      }));
    });
    assert.equal(observed?.inputTokens, 800);

    await act(async () => { provider = providerB; renderer?.update(<Probe />); });
    assert.equal(observed, null);
    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a', provider: providerA, modelId: 'model-a',
        estimatedInputTokens: 900, contextWindow: 16_000,
        contextWindowSource: 'manual', providerConfigId: providerA.id,
      }));
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a', provider: providerB, modelId: 'model-a',
        estimatedInputTokens: 1_000, contextWindow: 32_000,
        contextWindowSource: 'manual', providerConfigId: providerB.id,
        backend: 'external-sdk',
      }));
    });
    assert.equal(observed, null);

    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a', provider: providerB, modelId: 'model-a',
        estimatedInputTokens: 1_100, contextWindow: 32_000,
        contextWindowSource: 'manual', providerConfigId: providerB.id,
      }));
    });
    assert.equal(observed?.inputTokens, 1_100);

    await act(async () => { modelId = 'model-b'; renderer?.update(<Probe />); });
    assert.equal(observed, null);
    await act(async () => { sessionId = 'session-b'; renderer?.update(<Probe />); });
    assert.equal(observed, null);
  } finally {
    await act(async () => { renderer?.unmount(); });
    subscribe.mock.restore();
  }
});
