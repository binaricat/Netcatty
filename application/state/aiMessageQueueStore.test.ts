import test from 'node:test';
import assert from 'node:assert/strict';
import {
  peekAgentRuntimeCleanup,
  registerAgentRuntimeCleanup,
  type GlobalTurnSettledListener,
} from '../../infrastructure/ai/harness/agentRuntimeHandle';
import {
  claimNextQueuedMessageForPreflight,
  clearSessionMessageQueue,
  demoteSessionPendingSteerMessages,
  enqueueSessionMessage,
  findScopedAutoSendQueueSessionId,
  getInFlightQueuedPreflight,
  getSessionQueuedMessages,
  hasScopedAutoSendQueue,
  isSessionQueueAutoSendPaused,
  pauseSessionQueueAutoSend,
  peekSessionQueuedMessage,
  prependSessionQueuedMessage,
  removeSessionQueuedMessage,
  resetSessionMessageQueueStoreForTests,
  resumeSessionQueueAutoSend,
  retargetDissolvedWorkspaceQueuedMessages,
  retargetReboundSessionQueuedMessages,
  retargetWorkspaceMemberLossQueuedMessages,
  shiftSessionQueuedMessage,
  takeSessionPendingSteerMessages,
} from './aiMessageQueueStore';

test('支持入队、移除、清空、出队和按会话隔离', () => {
  resetSessionMessageQueueStoreForTests();

  enqueueSessionMessage({
    id: 'm1',
    sessionId: 's1',
    text: 'first',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'queued',
  });
  enqueueSessionMessage({
    id: 'm2',
    sessionId: 's1',
    text: 'second',
    attachments: [],
    selectedUserSkillSlugs: ['deploy'],
    createdAt: 2,
    deliveryState: 'steer-fallback',
    fallbackReason: 'not-steerable',
  });
  enqueueSessionMessage({
    id: 'm3',
    sessionId: 's2',
    text: 'other session',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 3,
    deliveryState: 'queued',
  });

  assert.deepEqual(getSessionQueuedMessages('s1').map((item) => item.id), ['m1', 'm2']);
  assert.deepEqual(getSessionQueuedMessages('s2').map((item) => item.id), ['m3']);

  const removed = removeSessionQueuedMessage('s1', 'm1');
  assert.equal(removed?.text, 'first');
  assert.deepEqual(getSessionQueuedMessages('s1').map((item) => item.id), ['m2']);

  const shifted = shiftSessionQueuedMessage('s1');
  assert.equal(shifted?.id, 'm2');
  assert.deepEqual(getSessionQueuedMessages('s1'), []);

  clearSessionMessageQueue('s2');
  assert.deepEqual(getSessionQueuedMessages('s2'), []);
});

test('支持原子取出待插嘴消息，并在暂停时保留队列且降级为普通排队', () => {
  resetSessionMessageQueueStoreForTests();

  enqueueSessionMessage({
    id: 's-1',
    sessionId: 'catty-1',
    text: 'change plan',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'pending-steer',
  });
  enqueueSessionMessage({
    id: 'q-1',
    sessionId: 'catty-1',
    text: 'follow up',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 2,
    deliveryState: 'queued',
  });

  pauseSessionQueueAutoSend('catty-1');
  assert.equal(isSessionQueueAutoSendPaused('catty-1'), true);
  assert.deepEqual(
    getSessionQueuedMessages('catty-1').map((item) => item.deliveryState),
    ['queued', 'queued'],
  );
  assert.deepEqual(takeSessionPendingSteerMessages('catty-1'), []);

  resumeSessionQueueAutoSend('catty-1');
  assert.equal(isSessionQueueAutoSendPaused('catty-1'), false);

  enqueueSessionMessage({
    id: 's-2',
    sessionId: 'catty-1',
    text: 'steer now',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 3,
    deliveryState: 'pending-steer',
  });
  const taken = takeSessionPendingSteerMessages('catty-1');
  assert.deepEqual(taken.map((item) => item.id), ['s-2']);
  assert.deepEqual(getSessionQueuedMessages('catty-1').map((item) => item.id), ['s-1', 'q-1']);

  enqueueSessionMessage({
    id: 's-3',
    sessionId: 'catty-1',
    text: 'steer then demote',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 4,
    deliveryState: 'pending-steer',
  });
  demoteSessionPendingSteerMessages('catty-1');
  assert.equal(
    getSessionQueuedMessages('catty-1').find((item) => item.id === 's-3')?.deliveryState,
    'queued',
  );
});

test('支持 peek 查看队首与失败时无损放回队首且去重', () => {
  resetSessionMessageQueueStoreForTests();

  const first = {
    id: 'q-1',
    sessionId: 's-race',
    text: 'first',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'queued' as const,
  };
  const second = {
    id: 'q-2',
    sessionId: 's-race',
    text: 'second',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 2,
    deliveryState: 'queued' as const,
  };
  enqueueSessionMessage(first);
  enqueueSessionMessage(second);

  assert.equal(peekSessionQueuedMessage('s-race')?.id, 'q-1');
  const shifted = shiftSessionQueuedMessage('s-race');
  assert.equal(shifted?.id, 'q-1');
  assert.deepEqual(getSessionQueuedMessages('s-race').map((i) => i.id), ['q-2']);

  // 预检提前返回时无损放回队首，重复放回不会产生重复条目
  prependSessionQueuedMessage(first);
  prependSessionQueuedMessage(first);
  assert.deepEqual(getSessionQueuedMessages('s-race').map((i) => i.id), ['q-1', 'q-2']);
});

test('工作区解散时将钉在该工作区的队列消息转移到继承终端并可由终端接管续发', () => {
  resetSessionMessageQueueStoreForTests();

  const inheritedSessions = [
    { id: 'chat-t1', scope: { type: 'terminal' as const, targetId: 'term-1' } },
  ];
  enqueueSessionMessage({
    id: 'q-ws',
    sessionId: 'chat-t1',
    text: 'continue after workspace dissolves',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 10,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-1',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-1' },
  });

  // 工作区存活时归工作区 W 负责，不归终端 T1
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'workspace', 'ws-1'), true);
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'terminal', 'term-1'), false);

  // 工作区 W 解散交接后，队列作用域转移到存活成员 terminal:term-1，终端 T1 立即可接管续发
  retargetDissolvedWorkspaceQueuedMessages('ws-1', inheritedSessions, {
    survivingTerminalIds: ['term-1'],
    preferredTerminalId: 'term-1',
  });
  assert.equal(getSessionQueuedMessages('chat-t1')[0]?.enqueuedScopeKey, 'terminal:term-1');
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'terminal', 'term-1'), true);
  assert.equal(findScopedAutoSendQueueSessionId(inheritedSessions, 'terminal', 'term-1'), 'chat-t1');
});

test('工作区 W 解散时，从外部历史终端 X 恢复的后台队列与预检交接给 W 的存活成员，绝不误交给终端 X', () => {
  resetSessionMessageQueueStoreForTests();

  const sessions = [
    { id: 'chat-from-x', scope: { type: 'terminal' as const, targetId: 'term-x' } },
  ];
  enqueueSessionMessage({
    id: 'q-preflight',
    sessionId: 'chat-from-x',
    text: 'in-flight follow-up in W',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-w',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-x' },
  });
  enqueueSessionMessage({
    id: 'q-bg',
    sessionId: 'chat-from-x',
    text: 'background queued follow-up in W',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 2,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-w',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-x' },
  });
  claimNextQueuedMessageForPreflight('chat-from-x');

  // 工作区 W 解散，存活成员为 term-1 / term-2（优选 term-2）；历史终端 term-x 不属于 W
  retargetDissolvedWorkspaceQueuedMessages('ws-w', sessions, {
    survivingTerminalIds: ['term-1', 'term-2'],
    preferredTerminalId: 'term-2',
  });

  // 后台队列与预检条目都交接给存活成员 term-2，外部终端 term-x 绝不能抢跑
  assert.equal(getInFlightQueuedPreflight('chat-from-x')?.enqueuedScopeKey, 'terminal:term-2');
  assert.equal(getSessionQueuedMessages('chat-from-x')[0]?.enqueuedScopeKey, 'terminal:term-2');
  assert.equal(hasScopedAutoSendQueue(sessions, 'terminal', 'term-2'), true);
  assert.equal(hasScopedAutoSendQueue(sessions, 'terminal', 'term-1'), false);
  assert.equal(hasScopedAutoSendQueue(sessions, 'terminal', 'term-x'), false);

  // 若解散时没有任何存活成员，则暂停自动续发并降级待插嘴项，避免落到外部终端 term-x
  resetSessionMessageQueueStoreForTests();
  enqueueSessionMessage({
    id: 'q-no-survivor',
    sessionId: 'chat-from-x',
    text: 'orphaned follow-up',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 3,
    deliveryState: 'pending-steer',
    enqueuedScopeKey: 'workspace:ws-gone',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-x' },
  });
  retargetDissolvedWorkspaceQueuedMessages('ws-gone', sessions, {
    survivingTerminalIds: [],
    preferredTerminalId: null,
  });
  assert.equal(isSessionQueueAutoSendPaused('chat-from-x'), true);
  assert.equal(getSessionQueuedMessages('chat-from-x')[0]?.deliveryState, 'queued');
  assert.equal(hasScopedAutoSendQueue(sessions, 'terminal', 'term-x'), false);
});

test('预检或排队期间已显式重绑到外部终端 Y 的条目，在旧工作区 W 解散时不被覆写或劫持', () => {
  resetSessionMessageQueueStoreForTests();

  enqueueSessionMessage({
    id: 'q-rebound-preflight',
    sessionId: 'chat-rebound',
    text: 'preflight item before explicit rebind',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-w',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
  });
  enqueueSessionMessage({
    id: 'q-rebound-queued',
    sessionId: 'chat-rebound',
    text: 'queued item before explicit rebind',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 2,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-w',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
  });

  // 第一条进入预检后，会话被显式重绑到外部终端 term-y
  const claimed = claimNextQueuedMessageForPreflight('chat-rebound');
  assert.equal(claimed?.id, 'q-rebound-preflight');
  const reboundSessions = [
    { id: 'chat-rebound', scope: { type: 'terminal' as const, targetId: 'term-y' } },
  ];

  // 即使在尚未同步队列快照时旧工作区 ws-w 解散，也不能将已重绑条目改写到存活成员 term-t
  retargetDissolvedWorkspaceQueuedMessages('ws-w', reboundSessions, {
    survivingTerminalIds: ['term-t'],
    preferredTerminalId: 'term-t',
  });
  assert.deepEqual(getInFlightQueuedPreflight('chat-rebound'), {
    sessionId: 'chat-rebound',
    enqueuedScopeKey: 'workspace:ws-w',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
  });
  assert.equal(getSessionQueuedMessages('chat-rebound')[0]?.enqueuedScopeKey, 'workspace:ws-w');
  assert.deepEqual(getSessionQueuedMessages('chat-rebound')[0]?.enqueuedSessionScope, {
    type: 'terminal',
    targetId: 'term-a',
  });
  // 旧工作区存活成员 term-t 绝不可接管，只有目标终端 term-y 拥有归属
  assert.equal(hasScopedAutoSendQueue(reboundSessions, 'terminal', 'term-t'), false);
  assert.equal(hasScopedAutoSendQueue(reboundSessions, 'terminal', 'term-y'), true);

  // 调用显式重绑同步后，队列与预检快照均明确归属到 term-y
  retargetReboundSessionQueuedMessages('chat-rebound', { type: 'terminal', targetId: 'term-y' });
  assert.deepEqual(getInFlightQueuedPreflight('chat-rebound'), {
    sessionId: 'chat-rebound',
    enqueuedScopeKey: 'terminal:term-y',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-y' },
  });
  assert.equal(getSessionQueuedMessages('chat-rebound')[0]?.enqueuedScopeKey, 'terminal:term-y');
  assert.equal(hasScopedAutoSendQueue(reboundSessions, 'terminal', 'term-y'), true);
});

test('存活工作区丢失成员终端并重绑活跃聊天后，保留该工作区的队列与预检归属且不影响后续显式 /rebind 拦截', () => {
  resetSessionMessageQueueStoreForTests();

  const beforeSessions = [
    { id: 'chat-a', scope: { type: 'terminal' as const, targetId: 'term-a' } },
  ];
  const afterMemberLossSessions = [
    { id: 'chat-a', scope: { type: 'terminal' as const, targetId: 'term-b' } },
  ];

  enqueueSessionMessage({
    id: 'q-1',
    sessionId: 'chat-a',
    text: 'first queued follow-up',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 1,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-1',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
  });
  enqueueSessionMessage({
    id: 'q-2',
    sessionId: 'chat-a',
    text: 'second queued follow-up',
    attachments: [],
    selectedUserSkillSlugs: [],
    createdAt: 2,
    deliveryState: 'queued',
    enqueuedScopeKey: 'workspace:ws-1',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-a' },
  });

  // 模拟第一条消息已进入预检，第二条仍在队列中时，三窗格工作区关闭了 term-a
  const claimed = claimNextQueuedMessageForPreflight('chat-a');
  assert.equal(claimed?.id, 'q-1');

  retargetWorkspaceMemberLossQueuedMessages('ws-1', beforeSessions, afterMemberLossSessions);

  // 工作区 W 继续保留对队列项与预检项的完整归属
  assert.deepEqual(getInFlightQueuedPreflight('chat-a'), {
    sessionId: 'chat-a',
    enqueuedScopeKey: 'workspace:ws-1',
    enqueuedSessionScope: { type: 'terminal', targetId: 'term-b' },
  });
  assert.equal(getSessionQueuedMessages('chat-a')[0]?.enqueuedScopeKey, 'workspace:ws-1');
  assert.deepEqual(getSessionQueuedMessages('chat-a')[0]?.enqueuedSessionScope, {
    type: 'terminal',
    targetId: 'term-b',
  });
  assert.equal(hasScopedAutoSendQueue(afterMemberLossSessions, 'workspace', 'ws-1'), true);

  // 后续若用户显式 /rebind 到外部终端 term-c，旧工作区 W 依然会被正确阻止
  const reboundSessions = [
    { id: 'chat-a', scope: { type: 'terminal' as const, targetId: 'term-c' } },
  ];
  assert.equal(hasScopedAutoSendQueue(reboundSessions, 'workspace', 'ws-1'), false);
  assert.equal(hasScopedAutoSendQueue(reboundSessions, 'terminal', 'term-c'), true);
});

test('AgentRuntime 发出 error 或 aborted 的 turnSettled 时，不依赖 UI 面板挂载即同步降级并暂停队列自动续发', () => {
  resetSessionMessageQueueStoreForTests();
  const previousRuntime = peekAgentRuntimeCleanup();
  const listeners = new Set<GlobalTurnSettledListener>();

  registerAgentRuntimeCleanup({
    clearChatSession: () => {},
    clearTerminalSession: () => {},
    subscribeTurnSettled: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  });

  try {
    enqueueSessionMessage({
      id: 'q-err',
      sessionId: 'chat-unmounted',
      text: 'should pause after background error',
      attachments: [],
      selectedUserSkillSlugs: [],
      createdAt: 1,
      deliveryState: 'pending-steer',
      enqueuedScopeKey: 'terminal:term-1',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-1' },
    });

    // 正常 completed 不应暂停队列
    for (const listener of listeners) {
      listener({ chatSessionId: 'chat-unmounted', turnId: 't-1', reason: 'completed' });
    }
    assert.equal(isSessionQueueAutoSendPaused('chat-unmounted'), false);
    assert.equal(getSessionQueuedMessages('chat-unmounted')[0]?.deliveryState, 'pending-steer');

    // 即使面板已卸载或切换为 New Chat，error 结算也会同步降级待插嘴项并暂停自动续发
    for (const listener of listeners) {
      listener({ chatSessionId: 'chat-unmounted', turnId: 't-2', reason: 'error' });
    }
    assert.equal(isSessionQueueAutoSendPaused('chat-unmounted'), true);
    assert.equal(getSessionQueuedMessages('chat-unmounted')[0]?.deliveryState, 'queued');
    assert.equal(
      hasScopedAutoSendQueue(
        [{ id: 'chat-unmounted', scope: { type: 'terminal', targetId: 'term-1' } }],
        'terminal',
        'term-1',
      ),
      false,
    );

    // 队列为空时若本轮失败，也必须记住失败暂停态，确保晚到的插嘴回退（steer-fallback）不会自动续发
    for (const listener of listeners) {
      listener({ chatSessionId: 'chat-late-fallback', turnId: 't-3', reason: 'error' });
    }
    assert.equal(isSessionQueueAutoSendPaused('chat-late-fallback'), true);
    enqueueSessionMessage({
      id: 'q-late-steer',
      sessionId: 'chat-late-fallback',
      text: 'late not-steerable fallback',
      attachments: [],
      selectedUserSkillSlugs: [],
      createdAt: 2,
      deliveryState: 'steer-fallback',
      fallbackReason: 'not-steerable',
      enqueuedScopeKey: 'terminal:term-1',
      enqueuedSessionScope: { type: 'terminal', targetId: 'term-1' },
    });
    assert.equal(isSessionQueueAutoSendPaused('chat-late-fallback'), true);
    assert.equal(
      hasScopedAutoSendQueue(
        [{ id: 'chat-late-fallback', scope: { type: 'terminal', targetId: 'term-1' } }],
        'terminal',
        'term-1',
      ),
      false,
    );
  } finally {
    if (previousRuntime) {
      registerAgentRuntimeCleanup(previousRuntime);
    }
  }
});
