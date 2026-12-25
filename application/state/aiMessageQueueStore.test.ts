import test from 'node:test';
import assert from 'node:assert/strict';
import {
  clearSessionMessageQueue,
  demoteSessionPendingSteerMessages,
  enqueueSessionMessage,
  findScopedAutoSendQueueSessionId,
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
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'workspace', 'ws-1', new Set(['ws-1'])), true);
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'terminal', 'term-1', new Set(['ws-1'])), false);

  // 工作区 W 解散交接后，队列作用域转移到 terminal:term-1，终端 T1 立即可接管续发
  retargetDissolvedWorkspaceQueuedMessages('ws-1', inheritedSessions);
  assert.equal(getSessionQueuedMessages('chat-t1')[0]?.enqueuedScopeKey, 'terminal:term-1');
  assert.equal(hasScopedAutoSendQueue(inheritedSessions, 'terminal', 'term-1', new Set()), true);
  assert.equal(findScopedAutoSendQueueSessionId(inheritedSessions, 'terminal', 'term-1', undefined, new Set()), 'chat-t1');
});
