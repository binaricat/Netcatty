import type { AISessionScope } from '../types';

export interface GlobalTurnSettledEvent {
  chatSessionId: string;
  turnId: string;
  reason: 'completed' | 'aborted' | 'error';
}

export type GlobalTurnSettledListener = (event: GlobalTurnSettledEvent) => void;

/**
 * Lets startup code clean up per-chat / per-terminal agent runtime state
 * without importing the runtime itself, which pulls the Catty harness and the
 * AI SDK providers into the startup bundle. globalAgentRuntime registers here
 * when it is created; before that there is no in-memory state to clear.
 */
export interface AgentRuntimeCleanup {
  clearChatSession(chatSessionId: string): void;
  clearChatTranscriptContext?(chatSessionId: string): void;
  clearTerminalSession(terminalSessionId: string): void;
  getActiveScope?(chatSessionId: string): AISessionScope | undefined;
  subscribeTurnSettled?(listener: GlobalTurnSettledListener): () => void;
}

let registeredRuntime: AgentRuntimeCleanup | null = null;
let unsubscribeRuntimeTurnSettled: (() => void) | null = null;
const globalTurnSettledListeners = new Set<GlobalTurnSettledListener>();

function dispatchGlobalTurnSettled(event: GlobalTurnSettledEvent): void {
  for (const listener of globalTurnSettledListeners) {
    try {
      listener(event);
    } catch (error) {
      console.error('[agentRuntimeHandle] Failed to notify global turnSettled listener:', error);
    }
  }
}

export function registerAgentRuntimeCleanup(runtime: AgentRuntimeCleanup): void {
  unsubscribeRuntimeTurnSettled?.();
  unsubscribeRuntimeTurnSettled = null;
  registeredRuntime = runtime;
  if (runtime.subscribeTurnSettled) {
    unsubscribeRuntimeTurnSettled = runtime.subscribeTurnSettled(dispatchGlobalTurnSettled);
  }
}

/**
 * 注册独立于 UI 面板挂载状态的全局 turnSettled 监听器，
 * 允许启动期模块在不静态引入 globalAgentRuntime 的前提下响应 per-session turn 结束事件。
 */
export function registerGlobalTurnSettledListener(listener: GlobalTurnSettledListener): () => void {
  globalTurnSettledListeners.add(listener);
  return () => {
    globalTurnSettledListeners.delete(listener);
  };
}

export function peekAgentRuntimeCleanup(): AgentRuntimeCleanup | null {
  return registeredRuntime;
}
