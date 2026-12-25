import { useSyncExternalStore } from 'react';
import {
  clearQueuedMessages,
  demotePendingSteerMessages,
  enqueueQueuedMessage,
  prependQueuedMessage,
  removeQueuedMessage,
  shiftQueuedMessage,
  takePendingSteerMessages,
  type QueuedChatMessage,
  type SessionMessageQueueMap,
} from '../../domain/aiMidTurnDelivery';

interface MessageQueueStoreState {
  queuesBySession: SessionMessageQueueMap;
  /** 记录被用户主动停止或因错误暂停自动续发的会话，保留队列由用户决定后续操作 */
  pausedAutoSendSessions: ReadonlySet<string>;
}

const EMPTY_QUEUE: readonly QueuedChatMessage[] = Object.freeze([]);

let storeState: MessageQueueStoreState = {
  queuesBySession: {},
  pausedAutoSendSessions: new Set<string>(),
};

const listeners = new Set<() => void>();

function emitChange(): void {
  for (const listener of listeners) {
    try {
      listener();
    } catch (error) {
      console.error('[aiMessageQueueStore] Failed to notify subscriber:', error);
    }
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getSessionQueuedMessages(sessionId: string | null | undefined): readonly QueuedChatMessage[] {
  if (!sessionId) return EMPTY_QUEUE;
  return storeState.queuesBySession[sessionId] ?? EMPTY_QUEUE;
}

/** 读取指定会话的队首待发送消息但不出队 */
export function peekSessionQueuedMessage(sessionId: string | null | undefined): QueuedChatMessage | undefined {
  if (!sessionId) return undefined;
  return storeState.queuesBySession[sessionId]?.[0];
}

export function isSessionQueueAutoSendPaused(sessionId: string | null | undefined): boolean {
  if (!sessionId) return false;
  return storeState.pausedAutoSendSessions.has(sessionId);
}

/** 判断指定会话是否存在未暂停的待自动续发队列 */
export function hasSessionAutoSendQueue(sessionId: string | null | undefined): boolean {
  if (!sessionId) return false;
  const items = storeState.queuesBySession[sessionId];
  return Boolean(items && items.length > 0 && !storeState.pausedAutoSendSessions.has(sessionId));
}

/** 判断指定面板作用域下的任意会话是否存在未暂停的待自动续发队列 */
export function hasScopedAutoSendQueue(
  sessions: ReadonlyArray<{ id: string; scope: { type: string; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
): boolean {
  for (const session of sessions) {
    if (session.scope.type !== scopeType) continue;
    if (scopeType !== 'global' && session.scope.targetId !== scopeTargetId) continue;
    if (hasSessionAutoSendQueue(session.id)) {
      return true;
    }
  }
  return false;
}

export function enqueueSessionMessage(message: QueuedChatMessage): void {
  const nextQueues = enqueueQueuedMessage(storeState.queuesBySession, message);
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
  };
  emitChange();
}

/** 将未成功消费的队列消息无损放回队首 */
export function prependSessionQueuedMessage(message: QueuedChatMessage): void {
  const nextQueues = prependQueuedMessage(storeState.queuesBySession, message);
  if (nextQueues === storeState.queuesBySession) return;
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
  };
  emitChange();
}

export function removeSessionQueuedMessage(sessionId: string, messageId: string): QueuedChatMessage | undefined {
  const existing = storeState.queuesBySession[sessionId];
  const target = existing?.find((item) => item.id === messageId);
  if (!target) return undefined;
  const nextQueues = removeQueuedMessage(storeState.queuesBySession, sessionId, messageId);
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  if (!nextQueues[sessionId]?.length) {
    nextPaused.delete(sessionId);
  }
  storeState = {
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
  return target;
}

export function clearSessionMessageQueue(sessionId: string): void {
  const hadQueue = Boolean(storeState.queuesBySession[sessionId]?.length);
  const hadPaused = storeState.pausedAutoSendSessions.has(sessionId);
  if (!hadQueue && !hadPaused) return;
  const nextQueues = clearQueuedMessages(storeState.queuesBySession, sessionId);
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  nextPaused.delete(sessionId);
  storeState = {
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
}

export function shiftSessionQueuedMessage(sessionId: string): QueuedChatMessage | undefined {
  const { next, map } = shiftQueuedMessage(storeState.queuesBySession, sessionId);
  if (!next) return undefined;
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  if (!map[sessionId]?.length) {
    nextPaused.delete(sessionId);
  }
  storeState = {
    queuesBySession: map,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
  return next;
}

/** 原子取出当前会话所有待步骤间插嘴的消息（供 Catty prepareStep 消费） */
export function takeSessionPendingSteerMessages(sessionId: string): QueuedChatMessage[] {
  const { taken, map } = takePendingSteerMessages(storeState.queuesBySession, sessionId);
  if (taken.length === 0) return [];
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  if (!map[sessionId]?.length) {
    nextPaused.delete(sessionId);
  }
  storeState = {
    queuesBySession: map,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
  return taken;
}

/** 将会话中的待插嘴条目降级为普通排队条目 */
export function demoteSessionPendingSteerMessages(sessionId: string): void {
  const nextQueues = demotePendingSteerMessages(storeState.queuesBySession, sessionId);
  if (nextQueues === storeState.queuesBySession) return;
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
  };
  emitChange();
}

/** 标记会话暂停自动续发队列（如用户点击停止或上轮出错），保留队列条目 */
export function pauseSessionQueueAutoSend(sessionId: string): void {
  const nextQueues = demotePendingSteerMessages(storeState.queuesBySession, sessionId);
  const alreadyPaused = storeState.pausedAutoSendSessions.has(sessionId);
  if (alreadyPaused && nextQueues === storeState.queuesBySession) return;
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  nextPaused.add(sessionId);
  storeState = {
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
}

/** 恢复会话自动续发能力（如开始新一轮发送或手动触发发送下一条） */
export function resumeSessionQueueAutoSend(sessionId: string): void {
  if (!storeState.pausedAutoSendSessions.has(sessionId)) return;
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  nextPaused.delete(sessionId);
  storeState = {
    ...storeState,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
}

/** 仅用于测试重置全局队列状态 */
export function resetSessionMessageQueueStoreForTests(): void {
  storeState = {
    queuesBySession: {},
    pausedAutoSendSessions: new Set<string>(),
  };
  emitChange();
}

/** 订阅指定会话的排队消息列表 */
export function useSessionMessageQueue(sessionId: string | null | undefined): readonly QueuedChatMessage[] {
  return useSyncExternalStore(
    subscribe,
    () => getSessionQueuedMessages(sessionId),
    () => EMPTY_QUEUE,
  );
}

/** 订阅指定会话是否处于“手动停止/错误暂停自动发送”状态 */
export function useIsSessionQueueAutoSendPaused(sessionId: string | null | undefined): boolean {
  return useSyncExternalStore(
    subscribe,
    () => isSessionQueueAutoSendPaused(sessionId),
    () => false,
  );
}

/** 订阅指定面板作用域下是否存在未暂停的待自动续发队列（用于隐藏侧边栏时保活续发消费者） */
export function useHasScopedAutoSendQueue(
  sessions: ReadonlyArray<{ id: string; scope: { type: string; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
): boolean {
  return useSyncExternalStore(
    subscribe,
    () => hasScopedAutoSendQueue(sessions, scopeType, scopeTargetId),
    () => false,
  );
}
