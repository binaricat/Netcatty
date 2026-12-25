import { useSyncExternalStore } from 'react';
import { registerGlobalTurnSettledListener } from '../../infrastructure/ai/harness/agentRuntimeHandle';
import {
  canPanelDrainQueuedMessage,
  clearQueuedMessages,
  demotePendingSteerMessages,
  enqueueQueuedMessage,
  isQueuedSessionOwnedByScope,
  prependQueuedMessage,
  removeQueuedMessage,
  shiftQueuedMessage,
  takePendingSteerMessages,
  type QueuedChatMessage,
  type SessionMessageQueueMap,
} from '../../domain/aiMidTurnDelivery';

interface InFlightQueuedPreflight {
  sessionId: string;
  enqueuedScopeKey?: string;
  enqueuedSessionScope?: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
}

interface MessageQueueStoreState {
  queuesBySession: SessionMessageQueueMap;
  /** 记录被用户主动停止或因错误暂停自动续发的会话，保留队列由用户决定后续操作 */
  pausedAutoSendSessions: ReadonlySet<string>;
  /** 记录已出队但仍处于异步 preflight 阶段的发送任务，防止隐藏侧边栏在进入 streaming 前卸载 */
  inFlightPreflightBySession: Record<string, InFlightQueuedPreflight>;
}

const EMPTY_QUEUE: readonly QueuedChatMessage[] = Object.freeze([]);

let storeState: MessageQueueStoreState = {
  queuesBySession: {},
  pausedAutoSendSessions: new Set<string>(),
  inFlightPreflightBySession: {},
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

/** 判断指定面板作用域下的任意会话是否存在未暂停的待自动续发队列或正在预检中的队列发送 */
export function hasScopedAutoSendQueue(
  sessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
): boolean {
  const panelScope = { type: scopeType, targetId: scopeTargetId };
  const panelScopeKey = `${scopeType}:${scopeTargetId ?? ''}`;
  for (const session of sessions) {
    const inFlight = storeState.inFlightPreflightBySession[session.id];
    if (
      inFlight
      && canPanelDrainQueuedMessage({
        panelScope,
        panelScopeKey,
        liveSessionScope: session.scope,
        enqueuedScopeKey: inFlight.enqueuedScopeKey,
        enqueuedSessionScope: inFlight.enqueuedSessionScope,
      })
    ) {
      return true;
    }
    if (!hasSessionAutoSendQueue(session.id)) continue;
    const head = storeState.queuesBySession[session.id]?.[0];
    if (
      head
      && canPanelDrainQueuedMessage({
        panelScope,
        panelScopeKey,
        liveSessionScope: session.scope,
        enqueuedScopeKey: head.enqueuedScopeKey,
        enqueuedSessionScope: head.enqueuedSessionScope,
      })
    ) {
      return true;
    }
  }
  return false;
}

/** 查找指定面板作用域下第一个存在未暂停排队消息且空闲的会话 ID（用于兜底自动续发） */
export function findScopedAutoSendQueueSessionId(
  sessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
  isSessionBusy?: (sessionId: string) => boolean,
): string | null {
  const panelScope = { type: scopeType, targetId: scopeTargetId };
  const panelScopeKey = `${scopeType}:${scopeTargetId ?? ''}`;
  for (const session of sessions) {
    if (!hasSessionAutoSendQueue(session.id)) continue;
    if (storeState.inFlightPreflightBySession[session.id]) continue;
    if (isSessionBusy?.(session.id)) continue;
    const head = storeState.queuesBySession[session.id]?.[0];
    if (
      head
      && canPanelDrainQueuedMessage({
        panelScope,
        panelScopeKey,
        liveSessionScope: session.scope,
        enqueuedScopeKey: head.enqueuedScopeKey,
        enqueuedSessionScope: head.enqueuedSessionScope,
      })
    ) {
      return session.id;
    }
  }
  return null;
}

/** 读取指定会话正在预检中的队列归属快照（用于在预检期间同步工作区交接后的最新作用域） */
export function getInFlightQueuedPreflight(
  sessionId: string | null | undefined,
): InFlightQueuedPreflight | undefined {
  if (!sessionId) return undefined;
  return storeState.inFlightPreflightBySession[sessionId];
}

/**
 * 存活工作区丢失成员终端时，若工作区活跃会话由已离开成员交接到存活成员或工作区自身，
 * 同步更新该会话钉在工作区（或已离开成员）上的队列与预检快照，
 * 避免被误判为显式 `/rebind` 而令存活工作区失去自动续发与手动发送权。
 */
export function retargetWorkspaceMemberLossQueuedMessages(
  workspaceId: string,
  previousSessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  nextSessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
): void {
  if (!workspaceId) return;
  const workspaceScopeKey = `workspace:${workspaceId}`;
  const prevScopeById = new Map(previousSessions.map((session) => [session.id, session.scope]));
  const retargetedById = new Map<
    string,
    {
      prevScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
      prevScopeKey: string;
      nextScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
    }
  >();

  for (const session of nextSessions) {
    const prevScope = prevScopeById.get(session.id);
    if (!prevScope) continue;
    if (prevScope.type === session.scope.type && prevScope.targetId === session.scope.targetId) {
      continue;
    }
    retargetedById.set(session.id, {
      prevScope: { type: prevScope.type, targetId: prevScope.targetId },
      prevScopeKey: `${prevScope.type}:${prevScope.targetId ?? ''}`,
      nextScope: { type: session.scope.type, targetId: session.scope.targetId },
    });
  }

  if (retargetedById.size === 0) return;
  let changed = false;

  const nextQueues: SessionMessageQueueMap = { ...storeState.queuesBySession };
  for (const [sessionId, retargeted] of retargetedById.entries()) {
    const items = storeState.queuesBySession[sessionId];
    if (!items || items.length === 0) continue;
    let sessionChanged = false;
    const updatedItems = items.map((item) => {
      if (
        item.enqueuedScopeKey !== workspaceScopeKey
        && item.enqueuedScopeKey !== retargeted.prevScopeKey
      ) {
        return item;
      }
      if (
        item.enqueuedSessionScope
        && !isQueuedSessionOwnedByScope(retargeted.prevScope, item.enqueuedSessionScope)
      ) {
        return item;
      }
      sessionChanged = true;
      changed = true;
      return {
        ...item,
        enqueuedScopeKey: workspaceScopeKey,
        enqueuedSessionScope: { ...retargeted.nextScope },
      };
    });
    if (sessionChanged) {
      nextQueues[sessionId] = updatedItems;
    }
  }

  const nextInFlight: Record<string, InFlightQueuedPreflight> = { ...storeState.inFlightPreflightBySession };
  for (const [sessionId, retargeted] of retargetedById.entries()) {
    const entry = storeState.inFlightPreflightBySession[sessionId];
    if (!entry) continue;
    if (
      entry.enqueuedScopeKey !== workspaceScopeKey
      && entry.enqueuedScopeKey !== retargeted.prevScopeKey
    ) {
      continue;
    }
    if (
      entry.enqueuedSessionScope
      && !isQueuedSessionOwnedByScope(retargeted.prevScope, entry.enqueuedSessionScope)
    ) {
      continue;
    }
    changed = true;
    nextInFlight[sessionId] = {
      ...entry,
      enqueuedScopeKey: workspaceScopeKey,
      enqueuedSessionScope: { ...retargeted.nextScope },
    };
  }

  if (!changed) return;
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
    inFlightPreflightBySession: nextInFlight,
  };
  emitChange();
}

/**
 * 显式 `/rebind` 或全局会话管理重绑作用域时，立即同步更新该会话的排队条目与预检归属快照，
 * 避免旧工作区随后解散时仍触碰这些已迁出的条目，并让目标面板立即接管归属。
 */
export function retargetReboundSessionQueuedMessages(
  sessionId: string,
  nextScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string },
): void {
  if (!sessionId) return;
  const nextScopeKey = `${nextScope.type}:${nextScope.targetId ?? ''}`;
  const normalizedScope = { type: nextScope.type, targetId: nextScope.targetId };
  let changed = false;

  const nextQueues: SessionMessageQueueMap = { ...storeState.queuesBySession };
  const existingItems = storeState.queuesBySession[sessionId];
  if (existingItems && existingItems.length > 0) {
    const updatedItems = existingItems.map((item) => {
      if (
        item.enqueuedScopeKey === nextScopeKey
        && item.enqueuedSessionScope
        && isQueuedSessionOwnedByScope(normalizedScope, item.enqueuedSessionScope)
      ) {
        return item;
      }
      changed = true;
      return {
        ...item,
        enqueuedScopeKey: nextScopeKey,
        enqueuedSessionScope: { ...normalizedScope },
      };
    });
    if (changed) {
      nextQueues[sessionId] = updatedItems;
    }
  }

  const nextInFlight: Record<string, InFlightQueuedPreflight> = { ...storeState.inFlightPreflightBySession };
  const inFlight = storeState.inFlightPreflightBySession[sessionId];
  if (
    inFlight
    && (
      inFlight.enqueuedScopeKey !== nextScopeKey
      || !inFlight.enqueuedSessionScope
      || !isQueuedSessionOwnedByScope(normalizedScope, inFlight.enqueuedSessionScope)
    )
  ) {
    changed = true;
    nextInFlight[sessionId] = {
      ...inFlight,
      enqueuedScopeKey: nextScopeKey,
      enqueuedSessionScope: { ...normalizedScope },
    };
  }

  if (!changed) return;
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
    inFlightPreflightBySession: nextInFlight,
  };
  emitChange();
}

/**
 * 工作区解散交接时，将钉在 `workspace:<workspaceId>` 上的排队条目与预检条目迁移到该工作区的存活成员终端：
 * - 若条目对应会话已通过显式 `/rebind` 偏离入队时的 `enqueuedSessionScope`，直接跳过以保留显式重绑归属；
 * - 若会话的 `liveScope` 已是该工作区的存活成员终端之一，则交接给该成员终端；
 * - 否则（包括从历史外部终端 X 恢复到工作区 W 并切去 New Chat 的后台队列会话），交接给工作区 W 的优选存活成员，
 *   绝不误交给无关的历史终端 X；
 * - 若工作区 W 解散时已无任何存活成员终端，则暂停自动续发并降级待插嘴项，避免队列在错误终端上下文中静默执行。
 */
export function retargetDissolvedWorkspaceQueuedMessages(
  workspaceId: string,
  sessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  options?: {
    survivingTerminalIds?: readonly string[];
    preferredTerminalId?: string | null;
  },
): void {
  if (!workspaceId) return;
  const dissolvedScopeKey = `workspace:${workspaceId}`;
  const sessionScopeById = new Map(sessions.map((session) => [session.id, session.scope]));
  const survivingTerminalIds = (options?.survivingTerminalIds ?? []).filter(Boolean);
  const survivingTerminalSet = new Set(survivingTerminalIds);
  const fallbackSurvivorTerminalId = (
    options?.preferredTerminalId && survivingTerminalSet.has(options.preferredTerminalId)
      ? options.preferredTerminalId
      : survivingTerminalIds[0]
  ) ?? null;

  const isAlreadyExplicitlyRebound = (
    liveScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } | undefined,
    enqueuedSessionScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } | undefined,
  ): boolean => Boolean(
    liveScope
    && enqueuedSessionScope
    && !isQueuedSessionOwnedByScope(liveScope, enqueuedSessionScope),
  );

  const resolveHandoffScopeKey = (
    liveScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } | undefined,
  ): string | undefined => {
    if (liveScope?.type === 'terminal' && liveScope.targetId && survivingTerminalSet.has(liveScope.targetId)) {
      return `terminal:${liveScope.targetId}`;
    }
    if (fallbackSurvivorTerminalId) {
      return `terminal:${fallbackSurvivorTerminalId}`;
    }
    return undefined;
  };

  let changed = false;
  const nextQueues: SessionMessageQueueMap = { ...storeState.queuesBySession };
  const nextPaused = new Set(storeState.pausedAutoSendSessions);

  for (const [sessionId, items] of Object.entries(storeState.queuesBySession)) {
    const liveScope = sessionScopeById.get(sessionId);
    const hasEligibleDissolvedItem = items.some((item) => (
      item.enqueuedScopeKey === dissolvedScopeKey
      && !isAlreadyExplicitlyRebound(liveScope, item.enqueuedSessionScope)
    ));
    if (!hasEligibleDissolvedItem) continue;
    const nextScopeKey = resolveHandoffScopeKey(liveScope);
    if (!nextScopeKey) {
      // 无存活工作区成员可接管：暂停自动续发并降级 pending-steer，保留原 dissolvedScopeKey 防止外部历史终端抢跑
      if (!nextPaused.has(sessionId)) {
        nextPaused.add(sessionId);
        changed = true;
      }
      const demoted = items.map((item) => (
        item.enqueuedScopeKey === dissolvedScopeKey
        && !isAlreadyExplicitlyRebound(liveScope, item.enqueuedSessionScope)
        && item.deliveryState === 'pending-steer'
          ? { ...item, deliveryState: 'queued' as const }
          : item
      ));
      if (demoted.some((item, idx) => item !== items[idx])) {
        nextQueues[sessionId] = demoted;
        changed = true;
      }
      continue;
    }
    let sessionChanged = false;
    const updatedItems = items.map((item) => {
      if (
        item.enqueuedScopeKey !== dissolvedScopeKey
        || isAlreadyExplicitlyRebound(liveScope, item.enqueuedSessionScope)
      ) {
        return item;
      }
      sessionChanged = true;
      changed = true;
      return {
        ...item,
        enqueuedScopeKey: nextScopeKey,
        ...(liveScope
          ? { enqueuedSessionScope: { type: liveScope.type, targetId: liveScope.targetId } }
          : {}),
      };
    });
    if (sessionChanged) {
      nextQueues[sessionId] = updatedItems;
    }
  }

  const nextInFlight: Record<string, InFlightQueuedPreflight> = { ...storeState.inFlightPreflightBySession };
  for (const [sessionId, entry] of Object.entries(storeState.inFlightPreflightBySession)) {
    if (entry.enqueuedScopeKey !== dissolvedScopeKey) continue;
    const liveScope = sessionScopeById.get(sessionId);
    // 已通过显式 /rebind 迁出该工作区的预检条目绝不覆写，防止回滚后抹掉显式重绑痕迹
    if (isAlreadyExplicitlyRebound(liveScope, entry.enqueuedSessionScope)) {
      continue;
    }
    const nextScopeKey = resolveHandoffScopeKey(liveScope);
    if (!nextScopeKey) {
      if (!nextPaused.has(sessionId)) {
        nextPaused.add(sessionId);
        changed = true;
      }
      continue;
    }
    changed = true;
    nextInFlight[sessionId] = {
      ...entry,
      enqueuedScopeKey: nextScopeKey,
      ...(liveScope
        ? { enqueuedSessionScope: { type: liveScope.type, targetId: liveScope.targetId } }
        : {}),
    };
  }

  if (!changed) return;
  storeState = {
    ...storeState,
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
    inFlightPreflightBySession: nextInFlight,
  };
  emitChange();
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
    ...storeState,
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
  return target;
}

export function clearSessionMessageQueue(sessionId: string): void {
  const hadQueue = Boolean(storeState.queuesBySession[sessionId]?.length);
  const hadPaused = storeState.pausedAutoSendSessions.has(sessionId);
  const hadInFlight = sessionId in storeState.inFlightPreflightBySession;
  if (!hadQueue && !hadPaused && !hadInFlight) return;
  const nextQueues = clearQueuedMessages(storeState.queuesBySession, sessionId);
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  nextPaused.delete(sessionId);
  const { [sessionId]: _removedInFlight, ...restInFlight } = storeState.inFlightPreflightBySession;
  storeState = {
    queuesBySession: nextQueues,
    pausedAutoSendSessions: nextPaused,
    inFlightPreflightBySession: restInFlight,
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
    ...storeState,
    queuesBySession: map,
    pausedAutoSendSessions: nextPaused,
  };
  emitChange();
  return next;
}

/** 原子出队并标记该会话处于预检中，防止取出最后一条后在进入 streaming 前触发隐藏面板卸载 */
export function claimNextQueuedMessageForPreflight(sessionId: string): QueuedChatMessage | undefined {
  const { next, map } = shiftQueuedMessage(storeState.queuesBySession, sessionId);
  if (!next) return undefined;
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  if (!map[sessionId]?.length) {
    nextPaused.delete(sessionId);
  }
  storeState = {
    queuesBySession: map,
    pausedAutoSendSessions: nextPaused,
    inFlightPreflightBySession: {
      ...storeState.inFlightPreflightBySession,
      [sessionId]: {
        sessionId,
        enqueuedScopeKey: next.enqueuedScopeKey,
        enqueuedSessionScope: next.enqueuedSessionScope,
      },
    },
  };
  emitChange();
  return next;
}

/** 释放指定会话的队列预检保活标记（进入 streaming 后或发送提前中止时调用） */
export function releaseQueuedMessagePreflight(sessionId: string): void {
  if (!(sessionId in storeState.inFlightPreflightBySession)) return;
  const { [sessionId]: _removed, ...restInFlight } = storeState.inFlightPreflightBySession;
  storeState = {
    ...storeState,
    inFlightPreflightBySession: restInFlight,
  };
  emitChange();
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
    ...storeState,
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
/**
 * 在 AgentRuntime 任意 turn 结束时同步处理队列失败/中止保护：
 * 完全独立于 UI 面板挂载状态与所有权集合，确保关闭侧边栏、切换 New Chat 或重挂载后，
 * 只要 turn 以 error 或 aborted 结束，立即降级待插嘴项并暂停该会话队列自动续发。
 */
export function handleAgentTurnSettledForQueue(
  chatSessionId: string,
  reason: 'completed' | 'aborted' | 'error',
): void {
  if (reason !== 'aborted' && reason !== 'error') return;
  if (getSessionQueuedMessages(chatSessionId).length === 0) return;
  demoteSessionPendingSteerMessages(chatSessionId);
  pauseSessionQueueAutoSend(chatSessionId);
}

registerGlobalTurnSettledListener(({ chatSessionId, reason }) => {
  handleAgentTurnSettledForQueue(chatSessionId, reason);
});

export function pauseSessionQueueAutoSend(sessionId: string): void {
  const nextQueues = demotePendingSteerMessages(storeState.queuesBySession, sessionId);
  const alreadyPaused = storeState.pausedAutoSendSessions.has(sessionId);
  if (alreadyPaused && nextQueues === storeState.queuesBySession) return;
  const nextPaused = new Set(storeState.pausedAutoSendSessions);
  nextPaused.add(sessionId);
  storeState = {
    ...storeState,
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
    inFlightPreflightBySession: {},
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

/** 订阅指定面板作用域下是否存在未暂停的待自动续发队列或预检中的队列发送 */
export function useHasScopedAutoSendQueue(
  sessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
): boolean {
  return useSyncExternalStore(
    subscribe,
    () => hasScopedAutoSendQueue(sessions, scopeType, scopeTargetId),
    () => false,
  );
}

/** 订阅指定面板作用域下第一个可立即兜底续发的空闲会话 ID */
export function useScopedReadyAutoSendSessionId(
  sessions: ReadonlyArray<{ id: string; scope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } }>,
  scopeType: 'terminal' | 'workspace' | 'global',
  scopeTargetId?: string,
  isSessionBusy?: (sessionId: string) => boolean,
): string | null {
  return useSyncExternalStore(
    subscribe,
    () => findScopedAutoSendQueueSessionId(sessions, scopeType, scopeTargetId, isSessionBusy),
    () => null,
  );
}
