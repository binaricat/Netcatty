import test from 'node:test';
import assert from 'node:assert/strict';
import {
  clearSessionMessageQueue,
  demoteSessionPendingSteerMessages,
  enqueueSessionMessage,
  getSessionQueuedMessages,
  isSessionQueueAutoSendPaused,
  pauseSessionQueueAutoSend,
  removeSessionQueuedMessage,
  resetSessionMessageQueueStoreForTests,
  resumeSessionQueueAutoSend,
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
