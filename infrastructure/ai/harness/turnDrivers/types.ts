import type { ModelMessage } from 'ai';
import type {
  AIPermissionMode,
  AIToolIntegrationMode,
  AISession,
  ChatMessage,
  ChatMessageAttachment,
  ExternalAgentConfig,
  ProviderConfig,
  WebSearchConfig,
} from '../../types';
import type { ExecutorContext } from '../../cattyAgent/executor';
import type { AgentBackend, AgentEvent, AgentEventListener } from '../types';
import type { MeasuredRequest } from '../contextBudget';
import type { ToolOutputStore } from '../toolOutputStore';
import type { ToolResultDedup } from '../toolResultDedup';
import type { SessionStateStore } from '../sessionState';
import type { DefaultTargetSessionHint } from '../../sdkAgentAdapter';
import type { AgentStopBridge } from '../agentStop';

export interface TerminalSessionInfo {
  sessionId: string;
  hostId?: string;
  hostname: string;
  label: string;
  os?: string;
  username?: string;
  protocol?: string;
  shellType?: string;
  deviceType?: string;
  connected: boolean;
  hostChain?: Array<{ hostId: string; label?: string; hostname?: string }>;
  activePortForwards?: Array<{
    ruleId: string;
    label?: string;
    type?: string;
    localPort?: number;
    status?: string;
  }>;
}

export interface TurnUiCallbacks {
  addMessageToSession: (sessionId: string, message: ChatMessage) => void;
  updateLastMessage: (sessionId: string, updater: (msg: ChatMessage) => ChatMessage) => void;
  updateMessageById: (sessionId: string, messageId: string, updater: (msg: ChatMessage) => ChatMessage) => void;
  reportStreamError: (sessionId: string, abortSignal: AbortSignal, err: unknown) => void;
  setStreamingForScope: (key: string, val: boolean) => void;
  getLatestSession?: (sessionId: string) => AISession | undefined;
  persistContextCompaction?: (
    sessionId: string,
    compaction: import('../../types').AISessionContextCompaction,
  ) => void;
  translate?: (key: string) => string;
}

export interface CattyStepSteerPayload {
  userMessageId: string;
  userText: string;
  prompt: string;
  attachments?: ChatMessageAttachment[];
  modelAttachments?: ChatMessageAttachment[];
  selectedUserSkillSlugs?: string[];
}

export interface CattyTurnContext {
  activeProvider: ProviderConfig | undefined;
  activeModelId: string;
  reasoningEffort?: string;
  scopeType: 'terminal' | 'workspace' | 'global';
  agentKind?: import('../../agentKinds').AgentKind;
  /** Trusted host only: tools still pass the main source-bound dispatcher. */
  delegated?: boolean;
  delegationTag?: string;
  allowedCapabilityIds?: readonly string[];
  scopeTargetId?: string;
  scopeLabel?: string;
  globalPermissionMode: AIPermissionMode;
  permissionMode?: AIPermissionMode;
  commandBlocklist?: string[];
  commandTimeout?: number;
  responseIdleTimeout?: number;
  toolOutputMaxChars?: number;
  terminalSessions: TerminalSessionInfo[];
  webSearchConfig?: WebSearchConfig | null;
  getExecutorContext?: () => ExecutorContext;
  autoTitleSession: (sessionId: string, text: string) => void;
  titleText?: string;
  selectedUserSkillSlugs?: string[];
  forceCompaction?: boolean;
  /** 步骤间插嘴回调：在进入下一步模型调用前原子取出待注入的插嘴消息 */
  consumePendingSteers?: () => CattyStepSteerPayload[];
  pluginContext?: import('../../pluginAiSidebarTypes').PluginAISidebarTurnContext | null;
}

export interface ExternalTurnContext {
  scopeType?: 'terminal' | 'workspace' | 'global';
  scopeTargetId?: string;
  delegationTag?: string;
  existingSessionId?: string;
  updateExternalSessionId?: (sessionId: string, externalSessionId: string | undefined) => void;
  historyMessages?: Array<{ role: 'user' | 'assistant'; content: string }>;
  terminalSessions: TerminalSessionInfo[];
  defaultTargetSession?: DefaultTargetSessionHint;
  providers: ProviderConfig[];
  selectedAgentModel?: string;
  chooseGrokMode?: boolean;
  toolIntegrationMode: AIToolIntegrationMode;
  selectedUserSkillSlugs?: string[];
  permissionMode: AIPermissionMode;
}

export interface CattyTurnInput {
  backend: 'catty';
  chatSessionId: string;
  sendScopeKey: string;
  userText: string;
  signal: AbortSignal;
  currentSession: AISession | undefined;
  assistantMsgId: string;
  context: CattyTurnContext;
  attachments?: ChatMessageAttachment[];
  maxIterations: number;
  bridge?: AgentStopBridge | null;
  ui: TurnUiCallbacks;
}

export interface ExternalTurnInput {
  backend: 'external-sdk';
  chatSessionId: string;
  assistantMsgId: string;
  userText: string;
  signal: AbortSignal;
  agentConfig: ExternalAgentConfig;
  attachedImages: Array<{ base64Data: string; mediaType: string; filename?: string; filePath?: string }>;
  context: ExternalTurnContext;
  bridge?: Record<string, (...args: unknown[]) => unknown> | null;
  ui: TurnUiCallbacks;
}

export type TurnInput = CattyTurnInput | ExternalTurnInput;

export interface TurnResult {
  turnId: string;
  reason: 'completed' | 'aborted' | 'error';
}

export type TurnSteerFailureReason =
  | 'not-steerable'
  | 'busy'
  | 'inactive'
  | 'unsupported'
  | 'cancelled'
  | 'failed';

export type TurnSteerResult =
  | { status: 'accepted'; assistantMessageId: string }
  | {
      status: TurnSteerFailureReason;
      message?: string;
      turnKind?: 'review' | 'compact';
    };

export interface TurnSteerInput {
  chatSessionId: string;
  userMessageId: string;
  userText: string;
  prompt: string;
  attachments?: ChatMessageAttachment[];
  attachedImages: Array<{
    base64Data: string;
    mediaType: string;
    filename?: string;
    filePath?: string;
  }>;
}

export interface TurnDriverContext {
  turnId: string;
  chatSessionId: string;
  sessionId: string;
  backend: AgentBackend;
  signal: AbortSignal;
  emit: (event: Omit<AgentEvent, 'turnId' | 'sessionId' | 'chatSessionId' | 'backend' | 'timestamp'> & Partial<Pick<AgentEvent, 'turnId' | 'sessionId' | 'chatSessionId' | 'backend' | 'timestamp'>>) => void;
  toolOutputStore: ToolOutputStore;
  toolResultDedup: ToolResultDedup;
  sessionStateStore: SessionStateStore;
  onEvent?: AgentEventListener;
}

export interface TurnDriverRunResult {
  /** 本轮最终是否以未恢复的终端错误结束（例如流内直接写入 errorInfo 且未抛异常的 provider 错误） */
  hadTerminalError?: boolean;
}

export interface TurnDriver {
  readonly backend: AgentBackend;
  run(input: TurnInput, ctx: TurnDriverContext): Promise<TurnDriverRunResult | void>;
  steer?(input: TurnSteerInput): Promise<TurnSteerResult>;
  abort?(chatSessionId: string): void;
}

export interface PrepareStepContextInput {
  messages: ModelMessage[];
  stepNumber: number;
  sessionId: string;
  chatSessionId?: string;
  providerId?: string | null;
  modelId?: string | null;
  contextWindow?: number;
  reservedTokens?: number;
  previousRequest?: MeasuredRequest;
  maxOutputTokens?: number;
  protectRecentMessages?: number;
  toolOutputStore?: ToolOutputStore;
  toolOutputMaxChars?: number;
  runtimeContext: import('../cattyRuntimeContext').CattyRuntimeContext;
  onEvent?: AgentEventListener;
}
