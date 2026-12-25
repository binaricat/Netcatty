import { globalTraceStore } from './traceStore';
import { stopAgentTurn } from './agentStop';
import type { AgentBackend, AgentEvent, AgentEventListener } from './types';
import { ToolOutputStore } from './toolOutputStore';
import { ToolResultDedup } from './toolResultDedup';
import { SessionStateStore } from './sessionState';
import type {
  TurnDriver,
  TurnInput,
  TurnResult,
  TurnSteerInput,
  TurnSteerResult,
} from './turnDrivers/types';
import { globalTwoPassCompactionCache } from './twoPassCompaction';
import { redactSecretsForModel, redactSecretsInValueForModel, setReversibleModelPrivacy } from './modelSecretRedaction';
import { globalTerminalMonitorGuard } from './terminalMonitorGuard';
import { netcattyBridge } from '../../services/netcattyBridge';
import type { AISessionScope } from '../types';
import { SHELL_READINESS_UNKNOWN_CODE } from '../aiChatStreamingSupport';

let turnCounter = 0;

function nextTurnId(): string {
  turnCounter += 1;
  return `turn-${Date.now()}-${turnCounter}`;
}

function isFailedToolResult(result: string): boolean {
  try {
    const parsed = JSON.parse(result) as Record<string, unknown>;
    // #4198 (round 2): an unrecognized prompt on a live shell is an actionable,
    // non-terminal state. Honour the preserved `code` so it is never stored as
    // an open-session blocker, even if an `error` field is present. All other
    // error codes keep the exact existing classification.
    if (parsed?.code === SHELL_READINESS_UNKNOWN_CODE) return false;
    return parsed?.ok === false || typeof parsed?.error === 'string';
  } catch {
    return false;
  }
}

interface ActiveTurn {
  turnId: string;
  backend: AgentBackend;
  driver: TurnDriver;
  scope?: AISessionScope;
}

export interface TurnSettledEvent {
  chatSessionId: string;
  turnId: string;
  backend: AgentBackend;
  reason: TurnResult['reason'];
}

export type TurnSettledListener = (event: TurnSettledEvent) => void;

export interface AgentRuntimeOptions {
  drivers: TurnDriver[];
  traceStore?: typeof globalTraceStore;
  sessionStateStore?: SessionStateStore;
}

export class AgentRuntime {
  private readonly drivers = new Map<AgentBackend, TurnDriver>();
  private readonly listeners = new Set<AgentEventListener>();
  private readonly turnSettledListeners = new Set<TurnSettledListener>();
  private readonly activeTurns = new Map<string, ActiveTurn>();
  private readonly activeTurnPromises = new Map<string, Promise<TurnResult>>();
  private readonly toolOutputStore = new ToolOutputStore();
  private readonly sessionStateStore: SessionStateStore;
  private readonly traceStore: typeof globalTraceStore;

  constructor(options: AgentRuntimeOptions) {
    for (const driver of options.drivers) {
      this.drivers.set(driver.backend, driver);
    }
    this.traceStore = options.traceStore ?? globalTraceStore;
    this.sessionStateStore = options.sessionStateStore ?? new SessionStateStore();
  }

  getToolOutputStore(chatSessionId: string): ToolOutputStore {
    void chatSessionId;
    return this.toolOutputStore;
  }

  getSessionStateStore(): SessionStateStore {
    return this.sessionStateStore;
  }

  getActiveScope(chatSessionId: string): AISessionScope | undefined {
    const scope = this.activeTurns.get(chatSessionId)?.scope;
    return scope ? { ...scope } : undefined;
  }

  clearChatTranscriptContext(chatSessionId: string): void {
    this.sessionStateStore.clear(chatSessionId);
    this.traceStore.clear(chatSessionId);
    globalTwoPassCompactionCache.clear(chatSessionId);
    globalTerminalMonitorGuard.clearPrefix(`${chatSessionId}:`);
  }

  clearChatSession(chatSessionId: string): void {
    setReversibleModelPrivacy(chatSessionId, false);
    void netcattyBridge.get()?.aiPrivacyClearSession?.(chatSessionId).catch(() => {});
    // Pruning retires the ID permanently. A transcript replacement keeps
    // this chat alive and must retain access to its archived output handles.
    this.toolOutputStore.prune(chatSessionId);
    this.clearChatTranscriptContext(chatSessionId);
  }

  clearTerminalSession(terminalSessionId: string): void {
    this.toolOutputStore.pruneTerminalSessionEverywhere(terminalSessionId);
  }

  async waitForActiveTurn(chatSessionId: string): Promise<void> {
    await this.activeTurnPromises.get(chatSessionId)?.catch(() => {});
  }

  subscribe(listener: AgentEventListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** 订阅任意 turn 彻底结束并释放 activeTurnPromises 后的生命周期事件（覆盖普通对话与 /compact 等） */
  subscribeTurnSettled(listener: TurnSettledListener): () => void {
    this.turnSettledListeners.add(listener);
    return () => {
      this.turnSettledListeners.delete(listener);
    };
  }

  async runTurn(input: TurnInput): Promise<TurnResult> {
    const driver = this.drivers.get(input.backend);
    if (!driver) {
      throw new Error(`No TurnDriver registered for backend "${input.backend}"`);
    }

    const chatSessionId = input.chatSessionId;
    if (this.activeTurnPromises.has(chatSessionId)) {
      const error = new Error(`Agent turn already in progress for session ${chatSessionId}`);
      (error as Error & { code?: string }).code = 'AGENT_TURN_BUSY';
      throw error;
    }

    const turnId = nextTurnId();
    const turnPromise = this.runTurnInternal(input, driver, turnId);
    this.activeTurnPromises.set(chatSessionId, turnPromise);
    let settledReason: TurnResult['reason'] = 'error';
    try {
      const result = await turnPromise;
      settledReason = result.reason;
      return result;
    } finally {
      if (this.activeTurnPromises.get(chatSessionId) === turnPromise) {
        this.activeTurnPromises.delete(chatSessionId);
      }
      const settledEvent: TurnSettledEvent = {
        chatSessionId,
        turnId,
        backend: input.backend,
        reason: settledReason,
      };
      for (const listener of this.turnSettledListeners) {
        try {
          listener(settledEvent);
        } catch (err) {
          console.error('[AgentRuntime] Failed to notify turnSettled listener:', err);
        }
      }
    }
  }

  private async runTurnInternal(input: TurnInput, driver: TurnDriver, turnId: string): Promise<TurnResult> {
    const chatSessionId = input.chatSessionId;
    const toolOutputStore = this.getToolOutputStore(chatSessionId);
    const toolResultDedup = new ToolResultDedup();
    toolResultDedup.beginTurn();
    const sessionStateStore = this.sessionStateStore;

    if (input.backend === 'catty') {
      sessionStateStore.mergeFromUserGoal(chatSessionId, input.userText);
    }

    this.activeTurns.set(chatSessionId, {
      turnId,
      backend: input.backend,
      driver,
      // History may be resumed in a different panel without changing its
      // saved binding. Keep the invoking scope stable for this entire turn.
      scope: input.context.scopeType ? {
        type: input.context.scopeType,
        targetId: input.context.scopeTargetId,
      } : undefined,
    });

    const toolCallMeta = new Map<string, { toolName: string; args: Record<string, unknown> }>();

    let hadFatalError = false;
    const emit = (
      partial: Omit<AgentEvent, 'turnId' | 'sessionId' | 'chatSessionId' | 'backend' | 'timestamp'>
        & Partial<Pick<AgentEvent, 'turnId' | 'sessionId' | 'chatSessionId' | 'backend' | 'timestamp'>>,
    ) => {
      let event = {
        id: partial.id,
        type: partial.type,
        sessionId: partial.sessionId ?? chatSessionId,
        chatSessionId: partial.chatSessionId ?? chatSessionId,
        backend: partial.backend ?? input.backend,
        timestamp: partial.timestamp ?? Date.now(),
        turnId: partial.turnId ?? turnId,
        ...partial,
      } as AgentEvent;

      if (event.type === 'error' && !event.recoverable) {
        hadFatalError = true;
      }

      if (event.type === 'tool_result') {
        event = {
          ...event,
          result: redactSecretsForModel(event.result, input.backend === 'catty' ? chatSessionId : undefined),
        };
      }

      if (event.type === 'tool_call') {
        event = {
          ...event,
          args: redactSecretsInValueForModel(event.args, input.backend === 'catty' ? chatSessionId : undefined),
        };
        toolCallMeta.set(event.toolCallId, {
          toolName: event.toolName,
          args: event.args,
        });
      }
      if (event.type === 'tool_result') {
        const toolResultIsError = event.isError || isFailedToolResult(event.result);
        const meta = toolCallMeta.get(event.toolCallId);
        const toolName = event.toolName ?? meta?.toolName;
        if (toolName) {
          // SDKs such as Claude omit names on results. Publish the same
          // per-turn correlation used below to downstream event consumers.
          event = { ...event, toolName };
          sessionStateStore.updateFromToolResult(
            chatSessionId,
            toolName,
            meta?.args,
            event.result,
            toolResultIsError,
          );
          if (
            !toolResultIsError
            && (toolName === 'session_close' || toolName === 'session.close')
            && typeof meta?.args.sessionId === 'string'
          ) {
            toolOutputStore.pruneTerminalSessionEverywhere(meta.args.sessionId);
          }
        }
      }
      if (event.type === 'model_delta' && event.text) {
        sessionStateStore.mergeFromAssistantContent(chatSessionId, event.text);
      }
      if (event.type === 'file_change' && event.status === 'completed') {
        sessionStateStore.mergeFileChanges(
          chatSessionId,
          event.changes.map(change => change.path),
        );
      }
      if (event.type === 'plan_update') {
        sessionStateStore.mergePlan(chatSessionId, event.items);
      }

      this.traceStore.append(event);
      for (const listener of this.listeners) {
        listener(event);
      }
    };

    emit({
      id: `turn-start-${turnId}`,
      type: 'turn_start',
      backendLabel: input.backend === 'external-sdk'
        ? ('agentConfig' in input ? input.agentConfig.name : undefined)
        : 'catty',
    } as AgentEvent);

    let reason: TurnResult['reason'] = 'completed';

    // 拦截本轮 driver 内部通过 ui.reportStreamError 吞掉的错误，使 turnSettled.reason 准确反映当前 turn 本身的成败
    const trackedInput: TurnInput = {
      ...input,
      ui: {
        ...input.ui,
        reportStreamError: (errSessionId, abortSignal, err) => {
          if (!abortSignal.aborted) {
            hadFatalError = true;
          }
          input.ui.reportStreamError(errSessionId, abortSignal, err);
        },
      },
    };

    try {
      await driver.run(trackedInput, {
        turnId,
        chatSessionId,
        sessionId: chatSessionId,
        backend: input.backend,
        signal: input.signal,
        emit,
        toolOutputStore,
        toolResultDedup,
        sessionStateStore,
      });
      if (input.signal.aborted) {
        reason = 'aborted';
      } else if (hadFatalError) {
        reason = 'error';
      }
    } catch (err) {
      reason = 'error';
      emit({
        id: `turn-error-${turnId}`,
        type: 'error',
        message: err instanceof Error ? err.message : String(err),
        recoverable: false,
      } as AgentEvent);
      throw err;
    } finally {
      emit({
        id: `turn-end-${turnId}`,
        type: 'turn_end',
        reason,
      } as AgentEvent);
      this.activeTurns.delete(chatSessionId);
    }

    return { turnId, reason };
  }

  async stopTurn(chatSessionId: string, reason: 'user' | 'slash' = 'user'): Promise<void> {
    const active = this.activeTurns.get(chatSessionId);
    active?.driver.abort?.(chatSessionId);
    await stopAgentTurn({
      chatSessionId,
      reason,
      backend: active?.backend ?? 'catty',
    });
    await this.waitForActiveTurn(chatSessionId);
  }

  async steerTurn(input: TurnSteerInput): Promise<TurnSteerResult> {
    const active = this.activeTurns.get(input.chatSessionId);
    if (!active) return { status: 'inactive' };
    if (!active.driver.steer) return { status: 'unsupported' };
    return active.driver.steer(input);
  }
}
