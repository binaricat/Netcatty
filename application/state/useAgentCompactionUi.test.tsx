import assert from 'node:assert/strict';
import test, { mock } from 'node:test';
import React from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

import type { AgentEvent } from '../../infrastructure/ai/harness/types';
import type { ProviderConfig } from '../../infrastructure/ai/types';
import { globalAgentRuntime } from '../../infrastructure/ai/harness/globalAgentRuntime';
import {
  formatCompactionUiText,
  shouldSurfaceCompletedCompaction,
  useAgentCompactionUi,
  useAgentContextUsage,
} from './useAgentCompactionUi';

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
      usedTokens: 80,
      contextWindow: 128_000,
    });

    // Legacy snapshots can still update estimates when their model matches.
    await act(async () => {
      listeners.at(-1)?.(makeContextSnapshot({
        sessionId: 'session-a',
        provider: providers[0],
        modelId: 'model-a',
        estimatedInputTokens: 140,
        contextWindow: 128_000,
      }));
    });
    assert.equal(observed?.usedTokens, 140);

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
    assert.equal(observed?.usedTokens, 150);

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
    assert.equal(observed?.usedTokens, 160);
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
    assert.equal(observed?.usedTokens, 800);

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
    assert.equal(observed?.usedTokens, 1_100);

    await act(async () => { modelId = 'model-b'; renderer?.update(<Probe />); });
    assert.equal(observed, null);
    await act(async () => { sessionId = 'session-b'; renderer?.update(<Probe />); });
    assert.equal(observed, null);
  } finally {
    await act(async () => { renderer?.unmount(); });
    subscribe.mock.restore();
  }
});

test('useAgentCompactionUi tracks running, completed, synchronous step, and aborted compactions (#4832)', async () => {
  const listeners: Array<(event: AgentEvent) => void> = [];
  const subscribe = mock.method(globalAgentRuntime, 'subscribe', listener => {
    listeners.push(listener);
    return () => {};
  });
  let observed: ReturnType<typeof useAgentCompactionUi> = null;
  const Probe = () => {
    observed = useAgentCompactionUi('chat-1');
    return null;
  };
  let renderer: ReactTestRenderer | undefined;

  try {
    await act(async () => { renderer = create(<Probe />); });
    assert.equal(observed, null);

    // 完成提示跨越本轮结束，在下一轮开始时清除。
    await act(async () => {
      listeners.at(-1)?.({
        id: 'cs-1',
        type: 'compaction_start',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 1,
        trigger: 'pre-turn',
      });
    });
    assert.deepEqual(observed, {
      sessionId: 'chat-1',
      trigger: 'pre-turn',
      phase: 'running',
    });
    await act(async () => {
      listeners.at(-1)?.({
        id: 'other-start',
        type: 'compaction_start',
        sessionId: 'other',
        chatSessionId: 'other',
        backend: 'catty',
        timestamp: 2,
        trigger: 'force',
      });
    });
    assert.equal(observed?.sessionId, 'chat-1');

    await act(async () => {
      listeners.at(-1)?.({
        id: 'c-1',
        type: 'compaction',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 2,
        trace: {
          trigger: 'pre-turn',
          estimatedTokensBefore: 8_500,
          estimatedTokensAfter: 2_100,
          messagesBefore: 5,
          messagesAfter: 4,
          compressedMessageCount: 4,
          retainedTailCount: 1,
          didTypedCompression: false,
          didLlmSummarize: true,
          did413Fallback: false,
        },
      });
    });
    assert.deepEqual(observed, {
      sessionId: 'chat-1',
      trigger: 'pre-turn',
      phase: 'completed',
      estimatedTokensBefore: 8_500,
      estimatedTokensAfter: 2_100,
    });

    await act(async () => {
      listeners.at(-1)?.({
        id: 'te-1',
        type: 'turn_end',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 3,
        reason: 'completed',
      });
    });
    assert.equal(observed?.phase, 'completed');

    await act(async () => {
      listeners.at(-1)?.({
        id: 'ts-2',
        type: 'turn_start',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 4,
      });
    });
    assert.equal(observed, null);

    // 同一批更新中开始并结束的压缩仍要展示结果。
    await act(async () => {
      const emit = listeners.at(-1)!;
      emit({
        id: 'cs-step',
        type: 'compaction_start',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 5,
        trigger: 'step',
      });
      emit({
        id: 'c-step',
        type: 'compaction',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 5,
        trace: {
          trigger: 'step',
          estimatedTokensBefore: 7_400,
          estimatedTokensAfter: 3_200,
          messagesBefore: 6,
          messagesAfter: 4,
          compressedMessageCount: 2,
          retainedTailCount: 4,
          didTypedCompression: true,
          didLlmSummarize: false,
          did413Fallback: false,
        },
      });
    });
    assert.deepEqual(observed, {
      sessionId: 'chat-1',
      trigger: 'step',
      phase: 'completed',
      estimatedTokensBefore: 7_400,
      estimatedTokensAfter: 3_200,
    });

    await act(async () => {
      listeners.at(-1)?.({
        id: 'cs-abort',
        type: 'compaction_start',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 6,
        trigger: 'pre-turn',
      });
    });
    assert.equal(observed?.phase, 'running');
    await act(async () => {
      listeners.at(-1)?.({
        id: 'te-abort',
        type: 'turn_end',
        sessionId: 'chat-1',
        chatSessionId: 'chat-1',
        backend: 'catty',
        timestamp: 7,
        reason: 'aborted',
      });
    });
    assert.equal(observed, null);

    assert.equal(shouldSurfaceCompletedCompaction({
      trigger: 'pre-turn',
      estimatedTokensBefore: 5_000,
      estimatedTokensAfter: 4_800,
      messagesBefore: 4,
      messagesAfter: 4,
      compressedMessageCount: 0,
      retainedTailCount: 4,
      didTypedCompression: true,
      didLlmSummarize: false,
      did413Fallback: false,
    }), false);

    const translate = (key: string, params?: Record<string, string | number>) => {
      if (key === 'ai.chat.compactionBanner') {
        return `Context compacted: ${params?.before}K -> ${params?.after}K tokens`;
      }
      return key;
    };
    assert.equal(
      formatCompactionUiText({
        sessionId: 'chat-1',
        trigger: 'pre-turn',
        phase: 'completed',
        estimatedTokensBefore: 8_500,
        estimatedTokensAfter: 2_100,
      }, translate),
      'Context compacted: 8.5K -> 2.1K tokens',
    );
    assert.equal(
      formatCompactionUiText({
        sessionId: 'chat-1',
        trigger: 'pre-turn',
        phase: 'completed',
        estimatedTokensBefore: 12_300,
        estimatedTokensAfter: 12_100,
      }, translate),
      'ai.chat.contextCompacted',
    );
  } finally {
    await act(async () => { renderer?.unmount(); });
    subscribe.mock.restore();
  }
});
