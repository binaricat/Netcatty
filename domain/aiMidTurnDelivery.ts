import type { AIToolIntegrationMode, ExternalAgentConfig, UploadedFile } from '../infrastructure/ai/types';
import { matchesManagedAgentConfig } from '../infrastructure/ai/managedAgents';
import type { TurnSteerFailureReason } from '../infrastructure/ai/harness/turnDrivers/types';

/** 流式输出期间新消息的投递方式：插嘴或排队 */
export type AIMidTurnDeliveryMode = 'steer' | 'queue';

/** Agent 支持的流式插嘴机制 */
export type AgentMidTurnSteerMechanism = 'native-turn' | 'step-boundary' | 'none';

/** Agent 的流式插嘴能力描述 */
export interface AgentMidTurnCapability {
  supportsSteer: boolean;
  steerMechanism: AgentMidTurnSteerMechanism;
}

/** 队列中待发送消息的状态 */
export type QueuedChatMessageDeliveryState = 'queued' | 'pending-steer' | 'steer-fallback';

/** 会话待发送队列中的单条消息 */
export interface QueuedChatMessage {
  id: string;
  sessionId: string;
  text: string;
  attachments: UploadedFile[];
  selectedUserSkillSlugs: string[];
  createdAt: number;
  deliveryState: QueuedChatMessageDeliveryState;
  fallbackReason?: TurnSteerFailureReason;
  /** 入队时发起该消息的面板作用域 key（例如 `terminal:t-1` 或 `workspace:ws-1`） */
  enqueuedScopeKey?: string;
  /** 入队时该会话已保存的作用域快照，用于识别后续是否发生显式 `/rebind` 迁移 */
  enqueuedSessionScope?: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
}

export type SessionMessageQueueMap = Record<string, QueuedChatMessage[]>;

/** 判断指定 Agent 是否支持运行中插嘴以及对应的插嘴机制 */
export function resolveAgentMidTurnCapability(
  agentId: string | null | undefined,
  externalAgentConfig?: Pick<ExternalAgentConfig, 'id' | 'command' | 'sdkBackend' | 'acpCommand' | 'codexRuntime'> | null,
): AgentMidTurnCapability {
  if (agentId === 'catty') {
    return {
      supportsSteer: true,
      steerMechanism: 'step-boundary',
    };
  }

  if (
    externalAgentConfig
    && matchesManagedAgentConfig(externalAgentConfig, 'codex')
    && externalAgentConfig.codexRuntime === 'app-server'
  ) {
    return {
      supportsSteer: true,
      steerMechanism: 'native-turn',
    };
  }

  return {
    supportsSteer: false,
    steerMechanism: 'none',
  };
}

/** 校验并清洗持久化存储的 Agent 级插嘴/排队配置映射 */
export function normalizeAgentMidTurnDeliveryMap(
  raw: unknown,
): Record<string, AIMidTurnDeliveryMode> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) {
    return {};
  }
  const normalized: Record<string, AIMidTurnDeliveryMode> = {};
  for (const [agentId, mode] of Object.entries(raw as Record<string, unknown>)) {
    if (!agentId) continue;
    if (mode === 'steer' || mode === 'queue') {
      normalized[agentId] = mode;
    }
  }
  return normalized;
}

/**
 * 计算当前 Agent 生效的流式投递模式：
 * - 不支持插嘴的 Agent 恒为排队模式
 * - 支持插嘴的 Agent 优先读取保存的 Agent 级配置，未配置时默认插嘴
 */
export function resolveEffectiveMidTurnDeliveryMode(
  agentId: string | null | undefined,
  externalAgentConfig: Pick<ExternalAgentConfig, 'id' | 'command' | 'sdkBackend' | 'acpCommand' | 'codexRuntime'> | null | undefined,
  savedMap: Record<string, AIMidTurnDeliveryMode> | null | undefined,
): AIMidTurnDeliveryMode {
  const capability = resolveAgentMidTurnCapability(agentId, externalAgentConfig);
  if (!capability.supportsSteer) {
    return 'queue';
  }
  const saved = agentId ? savedMap?.[agentId] : undefined;
  return saved === 'queue' ? 'queue' : 'steer';
}

/**
 * 判断原生插嘴（如 Codex turn/steer）未返回 accepted 时，是否可以安全转入排队队列自动续发：
 * - `not-steerable` / `busy` / `inactive` / `unsupported` 属于明确未被服务端接受（或发送前拦截），可安全自动入队
 * - `cancelled`（主动停止或晚回执）与 `failed`（可能是 30s RPC 超时等不确定送达状态）绝不自动重试，防止重复执行指令
 */
export function shouldFallbackSteerFailureToQueue(reason: TurnSteerFailureReason): boolean {
  return (
    reason === 'not-steerable'
    || reason === 'busy'
    || reason === 'inactive'
    || reason === 'unsupported'
  );
}

/**
 * 校验排队会话当前是否仍归属于目标面板作用域，
 * 防止预检期间会话通过 /rebind 等迁移到其他终端或工作区后仍在旧面板上启动执行。
 */
export function isQueuedSessionOwnedByScope(
  sessionScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } | null | undefined,
  panelScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string },
): boolean {
  if (!sessionScope) return false;
  if (sessionScope.type !== panelScope.type) return false;
  if (panelScope.type === 'global') return true;
  return sessionScope.targetId === panelScope.targetId;
}

/**
 * 判断当前面板是否应执行指定排队消息：
 * - 若会话在入队后发生了显式作用域迁移（如 `/rebind` 使 `liveSessionScope` 偏离 `enqueuedSessionScope`），
 *   则原面板不再执行，必须交由归属于新 `liveSessionScope` 的目标面板执行；
 * - 若入队时的 `enqueuedScopeKey` 指向的工作区已经解散（不在 `liveWorkspaceIds` 中），
 *   不再被已消失的工作区锁死，直接回退到当前归属面板 `liveSessionScope` 执行；
 * - 若未发生迁移，则允许原入队面板（兼容合并工作区继续终端会话、跨工作区恢复历史会话）或归属面板执行。
 */
export function canPanelDrainQueuedMessage(options: {
  panelScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
  panelScopeKey: string;
  liveSessionScope: { type: 'terminal' | 'workspace' | 'global'; targetId?: string } | null | undefined;
  enqueuedScopeKey?: string;
  enqueuedSessionScope?: { type: 'terminal' | 'workspace' | 'global'; targetId?: string };
  liveWorkspaceIds?: ReadonlySet<string>;
}): boolean {
  const {
    panelScope,
    panelScopeKey,
    liveSessionScope,
    enqueuedScopeKey,
    enqueuedSessionScope,
    liveWorkspaceIds,
  } = options;
  if (!liveSessionScope) return false;
  const scopeWasRebound = Boolean(
    enqueuedSessionScope
    && !isQueuedSessionOwnedByScope(liveSessionScope, enqueuedSessionScope),
  );
  if (scopeWasRebound) {
    return isQueuedSessionOwnedByScope(liveSessionScope, panelScope);
  }
  if (enqueuedScopeKey) {
    if (enqueuedScopeKey === panelScopeKey) {
      return true;
    }
    if (enqueuedScopeKey.startsWith('workspace:') && liveWorkspaceIds) {
      const enqueuedWorkspaceId = enqueuedScopeKey.slice('workspace:'.length);
      if (enqueuedWorkspaceId && !liveWorkspaceIds.has(enqueuedWorkspaceId)) {
        return isQueuedSessionOwnedByScope(liveSessionScope, panelScope);
      }
    }
    return false;
  }
  return isQueuedSessionOwnedByScope(liveSessionScope, panelScope);
}

/**
 * 判断目标会话是否允许携带 Vault Note 附件：
 * - 内置 Catty 始终支持（包含普通发送、排队发送与步骤间插嘴）
 * - 外部 Agent 仅在 MCP 工具模式下支持；运行中实时外部插嘴受限于本轮启动工具集不可启用，新一轮排队发送则允许
 */
export function canAgentSessionUseNoteMentions(options: {
  agentId: string;
  toolIntegrationMode: AIToolIntegrationMode;
  isMidTurnExternalSteer: boolean;
}): boolean {
  if (options.agentId === 'catty') return true;
  return options.toolIntegrationMode === 'mcp' && !options.isMidTurnExternalSteer;
}

/** 将一条待发送消息追加到指定会话队列末尾 */
export function enqueueQueuedMessage(
  map: SessionMessageQueueMap,
  message: QueuedChatMessage,
): SessionMessageQueueMap {
  const existing = map[message.sessionId] ?? [];
  return {
    ...map,
    [message.sessionId]: [...existing, message],
  };
}

/** 将一条待发送消息放回指定会话队首（用于预检阶段未能发送时的无损回滚） */
export function prependQueuedMessage(
  map: SessionMessageQueueMap,
  message: QueuedChatMessage,
): SessionMessageQueueMap {
  const existing = map[message.sessionId] ?? [];
  if (existing.some((item) => item.id === message.id)) {
    return map;
  }
  return {
    ...map,
    [message.sessionId]: [message, ...existing],
  };
}

/** 从指定会话队列中移除单条消息 */
export function removeQueuedMessage(
  map: SessionMessageQueueMap,
  sessionId: string,
  messageId: string,
): SessionMessageQueueMap {
  const existing = map[sessionId];
  if (!existing || existing.length === 0) return map;
  const next = existing.filter((item) => item.id !== messageId);
  if (next.length === existing.length) return map;
  if (next.length === 0) {
    const { [sessionId]: _removed, ...rest } = map;
    return rest;
  }
  return {
    ...map,
    [sessionId]: next,
  };
}

/** 清空指定会话的全部排队消息 */
export function clearQueuedMessages(
  map: SessionMessageQueueMap,
  sessionId: string,
): SessionMessageQueueMap {
  if (!(sessionId in map)) return map;
  const { [sessionId]: _removed, ...rest } = map;
  return rest;
}

/** 从指定会话队首取出一条消息 */
export function shiftQueuedMessage(
  map: SessionMessageQueueMap,
  sessionId: string,
): { next: QueuedChatMessage | undefined; map: SessionMessageQueueMap } {
  const existing = map[sessionId];
  if (!existing || existing.length === 0) {
    return { next: undefined, map };
  }
  const [next, ...restItems] = existing;
  if (restItems.length === 0) {
    const { [sessionId]: _removed, ...rest } = map;
    return { next, map: rest };
  }
  return {
    next,
    map: {
      ...map,
      [sessionId]: restItems,
    },
  };
}

/** 原子取出指定会话中全部等待下一步注入的插嘴消息，保留其他普通排队消息 */
export function takePendingSteerMessages(
  map: SessionMessageQueueMap,
  sessionId: string,
): { taken: QueuedChatMessage[]; map: SessionMessageQueueMap } {
  const existing = map[sessionId];
  if (!existing || existing.length === 0) {
    return { taken: [], map };
  }
  const taken: QueuedChatMessage[] = [];
  const remaining: QueuedChatMessage[] = [];
  for (const item of existing) {
    if (item.deliveryState === 'pending-steer') {
      taken.push(item);
    } else {
      remaining.push(item);
    }
  }
  if (taken.length === 0) {
    return { taken: [], map };
  }
  if (remaining.length === 0) {
    const { [sessionId]: _removed, ...rest } = map;
    return { taken, map: rest };
  }
  return {
    taken,
    map: {
      ...map,
      [sessionId]: remaining,
    },
  };
}

/** 将待插嘴条目降级为普通排队条目（如手动停止或切换为排队模式时） */
export function demotePendingSteerMessages(
  map: SessionMessageQueueMap,
  sessionId: string,
): SessionMessageQueueMap {
  const existing = map[sessionId];
  if (!existing || existing.length === 0) return map;
  let changed = false;
  const next = existing.map((item) => {
    if (item.deliveryState !== 'pending-steer') return item;
    changed = true;
    return {
      ...item,
      deliveryState: 'queued' as const,
    };
  });
  if (!changed) return map;
  return {
    ...map,
    [sessionId]: next,
  };
}
