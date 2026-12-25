import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canAgentSessionUseNoteMentions,
  canPanelDrainQueuedMessage,
  clearQueuedMessages,
  demotePendingSteerMessages,
  enqueueQueuedMessage,
  isQueuedSessionOwnedByScope,
  normalizeAgentMidTurnDeliveryMap,
  removeQueuedMessage,
  resolveAgentMidTurnCapability,
  resolveEffectiveMidTurnDeliveryMode,
  shiftQueuedMessage,
  shouldFallbackSteerFailureToQueue,
  takePendingSteerMessages,
  type QueuedChatMessage,
} from './aiMidTurnDelivery';

function createQueuedItem(overrides: Partial<QueuedChatMessage> = {}): QueuedChatMessage {
  return {
    id: overrides.id ?? 'q-1',
    sessionId: overrides.sessionId ?? 'session-1',
    text: overrides.text ?? 'hello',
    attachments: overrides.attachments ?? [],
    selectedUserSkillSlugs: overrides.selectedUserSkillSlugs ?? [],
    createdAt: overrides.createdAt ?? 1000,
    deliveryState: overrides.deliveryState ?? 'queued',
    ...(overrides.fallbackReason ? { fallbackReason: overrides.fallbackReason } : {}),
  };
}

test('正确识别不同 Agent 的运行中插嘴能力', () => {
  assert.deepEqual(resolveAgentMidTurnCapability('catty'), {
    supportsSteer: true,
    steerMechanism: 'step-boundary',
  });

  assert.deepEqual(
    resolveAgentMidTurnCapability('discovered_codex', {
      id: 'discovered_codex',
      command: 'codex',
      sdkBackend: 'codex',
      codexRuntime: 'app-server',
    }),
    {
      supportsSteer: true,
      steerMechanism: 'native-turn',
    },
  );

  assert.deepEqual(
    resolveAgentMidTurnCapability('discovered_codex', {
      id: 'discovered_codex',
      command: 'codex',
      sdkBackend: 'codex',
      codexRuntime: 'sdk',
    }),
    {
      supportsSteer: false,
      steerMechanism: 'none',
    },
  );

  assert.deepEqual(
    resolveAgentMidTurnCapability('discovered_claude', {
      id: 'discovered_claude',
      command: 'claude',
      sdkBackend: 'claude',
    }),
    {
      supportsSteer: false,
      steerMechanism: 'none',
    },
  );
});

test('根据能力和已保存配置解析生效的投递模式', () => {
  const codexAppServer = {
    id: 'discovered_codex',
    command: 'codex',
    sdkBackend: 'codex',
    codexRuntime: 'app-server' as const,
  };
  const claudeAgent = {
    id: 'discovered_claude',
    command: 'claude',
    sdkBackend: 'claude',
  };

  assert.equal(resolveEffectiveMidTurnDeliveryMode('catty', undefined, {}), 'steer');
  assert.equal(resolveEffectiveMidTurnDeliveryMode('catty', undefined, { catty: 'queue' }), 'queue');
  assert.equal(resolveEffectiveMidTurnDeliveryMode('discovered_codex', codexAppServer, {}), 'steer');
  assert.equal(
    resolveEffectiveMidTurnDeliveryMode('discovered_codex', codexAppServer, { discovered_codex: 'queue' }),
    'queue',
  );
  assert.equal(
    resolveEffectiveMidTurnDeliveryMode('discovered_claude', claudeAgent, { discovered_claude: 'steer' }),
    'queue',
  );
});

test('过滤无效的持久化配置值', () => {
  assert.deepEqual(
    normalizeAgentMidTurnDeliveryMap({
      catty: 'queue',
      discovered_codex: 'steer',
      bad: 'invalid',
      '': 'steer',
    }),
    {
      catty: 'queue',
      discovered_codex: 'steer',
    },
  );
  assert.deepEqual(normalizeAgentMidTurnDeliveryMap(null), {});
  assert.deepEqual(normalizeAgentMidTurnDeliveryMap(['steer']), {});
});

test('支持入队、移除、清空、出队、取出待插嘴和降级操作', () => {
  let map = enqueueQueuedMessage({}, createQueuedItem({ id: 'q-1', deliveryState: 'pending-steer' }));
  map = enqueueQueuedMessage(map, createQueuedItem({ id: 'q-2', deliveryState: 'queued', text: 'second' }));
  map = enqueueQueuedMessage(map, createQueuedItem({ id: 'q-3', deliveryState: 'pending-steer', text: 'third' }));

  const takenResult = takePendingSteerMessages(map, 'session-1');
  assert.deepEqual(takenResult.taken.map((item) => item.id), ['q-1', 'q-3']);
  assert.deepEqual(takenResult.map['session-1']?.map((item) => item.id), ['q-2']);

  const demoted = demotePendingSteerMessages(map, 'session-1');
  assert.deepEqual(demoted['session-1']?.map((item) => item.deliveryState), ['queued', 'queued', 'queued']);

  const shifted = shiftQueuedMessage(demoted, 'session-1');
  assert.equal(shifted.next?.id, 'q-1');
  assert.deepEqual(shifted.map['session-1']?.map((item) => item.id), ['q-2', 'q-3']);

  const removed = removeQueuedMessage(shifted.map, 'session-1', 'q-2');
  assert.deepEqual(removed['session-1']?.map((item) => item.id), ['q-3']);

  const cleared = clearQueuedMessages(removed, 'session-1');
  assert.equal(cleared['session-1'], undefined);
});

test('原生插嘴失败降级判断仅允许明确未送达的状态自动入队，排除 cancelled 与不确定的 failed', () => {
  assert.equal(shouldFallbackSteerFailureToQueue('not-steerable'), true);
  assert.equal(shouldFallbackSteerFailureToQueue('busy'), true);
  assert.equal(shouldFallbackSteerFailureToQueue('inactive'), true);
  assert.equal(shouldFallbackSteerFailureToQueue('unsupported'), true);
  assert.equal(shouldFallbackSteerFailureToQueue('failed'), false);
  assert.equal(shouldFallbackSteerFailureToQueue('cancelled'), false);
});

test('排队会话作用域归属校验在会话被迁移到其他终端后返回 false', () => {
  assert.equal(
    isQueuedSessionOwnedByScope(
      { type: 'terminal', targetId: 'term-a' },
      { type: 'terminal', targetId: 'term-a' },
    ),
    true,
  );
  assert.equal(
    isQueuedSessionOwnedByScope(
      { type: 'terminal', targetId: 'term-b' },
      { type: 'terminal', targetId: 'term-a' },
    ),
    false,
  );
  assert.equal(
    isQueuedSessionOwnedByScope(
      { type: 'workspace', targetId: 'ws-1' },
      { type: 'terminal', targetId: 'term-a' },
    ),
    false,
  );
  assert.equal(
    isQueuedSessionOwnedByScope(
      { type: 'global' },
      { type: 'global' },
    ),
    true,
  );
});

test('队列投递归属判断支持合并工作区与历史恢复会话，同时拦截显式 /rebind 迁移后的旧面板', () => {
  // 合并工作区继续旧终端会话：session.scope 仍为 terminal:term-1，但发起面板为 workspace:ws-1
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'workspace', targetId: 'ws-1' },
      panelScopeKey: 'workspace:ws-1',
      liveSessionScope: { type: 'terminal', targetId: 'term-1' },
      enqueuedScopeKey: 'workspace:ws-1',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-1' },
    }),
    true,
  );

  // 显式 /rebind 后：liveSessionScope 已由 terminal:term-a 改为 terminal:term-b
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'terminal', targetId: 'term-a' },
      panelScopeKey: 'terminal:term-a',
      liveSessionScope: { type: 'terminal', targetId: 'term-b' },
      enqueuedScopeKey: 'terminal:term-a',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
    }),
    false,
  );
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'terminal', targetId: 'term-b' },
      panelScopeKey: 'terminal:term-b',
      liveSessionScope: { type: 'terminal', targetId: 'term-b' },
      enqueuedScopeKey: 'terminal:term-a',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
    }),
    true,
  );

  // 队列钉在工作区 W 时，未经显式交接前不允许底层终端或历史终端面板抢跑
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'terminal', targetId: 'term-1' },
      panelScopeKey: 'terminal:term-1',
      liveSessionScope: { type: 'terminal', targetId: 'term-1' },
      enqueuedScopeKey: 'workspace:ws-1',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-1' },
    }),
    false,
  );
  // 历史终端 X 的会话在工作区 W 解散后交接给存活成员 term-2：仅 term-2 可执行，X 不得抢跑
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'terminal', targetId: 'term-x' },
      panelScopeKey: 'terminal:term-x',
      liveSessionScope: { type: 'terminal', targetId: 'term-x' },
      enqueuedScopeKey: 'terminal:term-2',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-x' },
    }),
    false,
  );
  assert.equal(
    canPanelDrainQueuedMessage({
      panelScope: { type: 'terminal', targetId: 'term-2' },
      panelScopeKey: 'terminal:term-2',
      liveSessionScope: { type: 'terminal', targetId: 'term-x' },
      enqueuedScopeKey: 'terminal:term-2',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-x' },
    }),
    true,
  );
});

test('按目标会话自身的 Agent 与投递类型判断是否允许携带 Vault Note 引用', () => {
  // Catty 始终支持，即使当前界面切去了正在流式的外部 Agent 也不受影响
  assert.equal(
    canAgentSessionUseNoteMentions({
      agentId: 'catty',
      toolIntegrationMode: 'skills',
      isMidTurnExternalSteer: false,
    }),
    true,
  );
  // 外部 Agent 在 MCP 模式下进行新一轮排队发送允许使用 Note 引用
  assert.equal(
    canAgentSessionUseNoteMentions({
      agentId: 'discovered_claude',
      toolIntegrationMode: 'mcp',
      isMidTurnExternalSteer: false,
    }),
    true,
  );
  // 外部 Agent 在实时插嘴（沿用旧 turn 启动工具集）或 skills 模式下不允许
  assert.equal(
    canAgentSessionUseNoteMentions({
      agentId: 'discovered_codex',
      toolIntegrationMode: 'mcp',
      isMidTurnExternalSteer: true,
    }),
    false,
  );
  assert.equal(
    canAgentSessionUseNoteMentions({
      agentId: 'discovered_claude',
      toolIntegrationMode: 'skills',
      isMidTurnExternalSteer: false,
    }),
    false,
  );
});
