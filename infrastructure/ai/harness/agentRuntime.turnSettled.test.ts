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

test('AgentRuntime 精确区分本轮通过 reportStreamError 报告的失败与随后成功完成的 /compact', async () => {
  let step = 0;
  const driver: TurnDriver = {
    backend: 'catty',
    async run(input) {
      step += 1;
      if (step === 1) {
        // 模拟 cattyTurnDriver 内部 catch 异常并调用 ui.reportStreamError（自身不抛异常）
        input.ui.reportStreamError(input.chatSessionId, input.signal, new Error('rate limit'));
        return;
      }
      // 第 2 轮为 /compact 成功返回
    },
  };

  const runtime = new AgentRuntime({ drivers: [driver] });
  const reasons: string[] = [];
  const unsubscribe = runtime.subscribeTurnSettled(({ reason }) => {
    reasons.push(reason);
  });

  try {
    await runtime.runTurn(createCattyInput('s-err-compact', '触发报错的一轮', false));
    await runtime.runTurn(createCattyInput('s-err-compact', '', true));
    assert.deepEqual(reasons, ['error', 'completed']);
  } finally {
    unsubscribe();
  }
});

test('AgentRuntime 忽略已被 driver 内部重试恢复的中间 error 事件，仅在终端失败时标记 error', async () => {
  const driver: TurnDriver = {
    backend: 'catty',
    async run(_input, ctx) {
      // 模拟 413 / 签名错误先作为 stream chunk 发出，但随后 driver 重试成功，未调用 reportStreamError
      ctx.emit({
        id: 'chunk-err-1',
        type: 'error',
        message: 'HTTP 413 Request Entity Too Large',
        recoverable: false,
      });
    },
  };

  const runtime = new AgentRuntime({ drivers: [driver] });
  const reasons: string[] = [];
  const unsubscribe = runtime.subscribeTurnSettled(({ reason }) => {
    reasons.push(reason);
  });

  try {
    const result = await runtime.runTurn(createCattyInput('s-recovered-413', '重试成功的一轮', false));
    assert.equal(result.reason, 'completed');
    assert.deepEqual(reasons, ['completed']);
  } finally {
    unsubscribe();
  }
});

test('AgentRuntime 将流内未恢复的终端错误分片（hadTerminalError: true）判定为 error 以暂停队列续发', async () => {
  const driver: TurnDriver = {
    backend: 'catty',
    async run(_input, ctx) {
      // 模拟普通上游 502 错误分片：processCattyStream 直接追加 errorInfo 并正常返回 hadTerminalError: true
      ctx.emit({
        id: 'chunk-err-502',
        type: 'error',
        message: 'upstream 502',
        recoverable: false,
      });
      return { hadTerminalError: true };
    },
  };

  const runtime = new AgentRuntime({ drivers: [driver] });
  const reasons: string[] = [];
  const unsubscribe = runtime.subscribeTurnSettled(({ reason }) => {
    reasons.push(reason);
  });

  try {
    const result = await runtime.runTurn(createCattyInput('s-terminal-502', '遇到 502 的一轮', false));
    assert.equal(result.reason, 'error');
    assert.deepEqual(reasons, ['error']);
  } finally {
    unsubscribe();
  }
});
