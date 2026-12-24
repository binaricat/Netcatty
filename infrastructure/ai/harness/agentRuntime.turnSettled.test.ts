import test from 'node:test';
import assert from 'node:assert/strict';
import { AgentRuntime } from './agentRuntime';
import type { TurnDriver, TurnInput } from './turnDrivers/types';

function createNoopUi() {
  return {
    addMessageToSession: () => {},
    updateLastMessage: () => {},
    updateMessageById: () => {},
    reportStreamError: () => {},
    setStreamingForScope: () => {},
  };
}

function createCattyInput(chatSessionId: string, userText: string, forceCompaction = false): TurnInput {
  return {
    backend: 'catty',
    chatSessionId,
    sendScopeKey: 'terminal:t-1',
    userText,
    signal: new AbortController().signal,
    currentSession: undefined,
    assistantMsgId: `assistant-${userText}`,
    maxIterations: 5,
    ui: createNoopUi(),
    context: {
      activeProvider: undefined,
      activeModelId: 'gpt-test',
      scopeType: 'terminal',
      globalPermissionMode: 'auto',
      terminalSessions: [],
      autoTitleSession: () => {},
      forceCompaction,
    },
  };
}

test('AgentRuntime.subscribeTurnSettled 在 turn 释放占用后触发，支持 /compact 结束后立即续发队列消息', async () => {
  const executedPrompts: string[] = [];
  const driver: TurnDriver = {
    backend: 'catty',
    async run(input) {
      if (input.backend !== 'catty') return;
      executedPrompts.push(input.context.forceCompaction ? '__compact__' : input.userText);
    },
  };

  const runtime = new AgentRuntime({ drivers: [driver] });
  const settledReasons: string[] = [];
  let followUpPromise: Promise<unknown> | null = null;

  const unsubscribe = runtime.subscribeTurnSettled(({ chatSessionId, reason }) => {
    settledReasons.push(reason);
    if (chatSessionId === 's-compact' && executedPrompts.length === 1 && reason === 'completed') {
      // 在 turnSettled 回调内立即启动下一轮 turn，不应触发 AGENT_TURN_BUSY
      followUpPromise = runtime.runTurn(createCattyInput('s-compact', '压缩完继续检查日志'));
    }
  });

  try {
    await runtime.runTurn(createCattyInput('s-compact', '', true));
    assert.ok(followUpPromise, '应在 compaction 结束后触发后续队列 turn');
    await followUpPromise;
    assert.deepEqual(executedPrompts, ['__compact__', '压缩完继续检查日志']);
    assert.deepEqual(settledReasons, ['completed', 'completed']);
  } finally {
    unsubscribe();
  }
});
