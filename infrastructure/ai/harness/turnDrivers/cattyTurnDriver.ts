import type { ModelMessage } from 'ai';
import type { AISession, AISessionContextCompaction } from '../../types';
import type { OpenAIChatAssistantFields } from '../../providerContinuation';
import {
  DEFAULT_PROTECT_RECENT_MESSAGES,
  estimateModelMessagesTokens,
  estimateUnknownTokens,
  findAdaptiveChatMessageCompactionSplitIndex,
  resolveContextWindowWithSource,
} from '../../contextCompaction';
import { compressMessagesForRequestTooLargeRetry } from '../../requestPayloadCompression';
import { buildSystemPrompt } from '../../cattyAgent/systemPrompt';
import {
  isWebSearchReady,
  normalizeCommandTimeoutSeconds,
  normalizeResponseIdleTimeoutSeconds,
  resolveOpenAIApi,
  resolveProviderStyle,
} from '../../types';
import {
  applyResponsesApiStatelessStoreOption,
  buildCattyReasoningProviderOptions,
  estimateReasoningOutputReserve,
  resolveEffectiveCattyReasoningEffort,
} from '../../cattyReasoning';
import { createModelFromConfig } from '../../sdk/providers';
import {
  createCattyToolsFromCatalog,
  type PendingRemoteScreenImage,
} from '../capabilityTools';
import { createInitialCattyRuntimeContext } from '../cattyRuntimeContext';
import { buildCattyCompactionTimeout } from '../streamTimeouts';
import type { ContextPrepareTrigger } from '../types';
import { prepareStepContext, extractLatestUserGoal, extractLatestUserRequest } from '../contextManager';
import { SYNTHETIC_REMOTE_SCREEN_MARKER } from '../staleContextPruner';
import { resolveModelVisionSupport } from '../../visionCapability';
import {
  compactCattyMessages,
  prepareCattyMessagesForStream,
} from '../cattyRuntime';
import {
  CattyContextBudgetError,
  computeHistoryBudget,
  computeStepBudget,
  computeTotalInputTokens,
  DEFAULT_MAX_OUTPUT_TOKENS,
  resolveRequestOutputBudget,
} from '../contextBudget';
import { resolveToolDefinitionsForBudget } from '../toolDefinitionBudget';
import { estimateTextTokens } from '../tokenEstimator';
import { clearChatSessionCancelled } from '../agentStop';
import { isInvalidAnthropicThinkingSignatureError, isRequestTooLargeError } from '../../errorClassifier';
import {
  providerAllowsAnthropicSignedThinkingRemoval,
  stripAnthropicSignedReasoningParts,
} from '../anthropicThinkingBinding';
import { getNetcattyBridge, generateId, resolveUserSkillsContext } from '../../aiChatStreamingSupport';
import {
  buildCattySdkMessages,
  collectOpenAIChatAssistantFieldsForMessages,
  rememberLiveOpenAIChatAssistantFields,
  collectPreservedTerminalWriteFingerprints,
  createContinuationContext,
  resolvePersistedAutoCompactionBoundary,
} from './cattyMessageBuilder';
import { hadToolProgressBeforeRequestTooLarge, processCattyStream } from './cattyStreamProcessor';
import type { CattyTurnInput, PrepareStepContextInput, TurnDriver, TurnDriverContext } from './types';
import { isInlineTextAttachment } from '../../../../application/state/terminalSelectionAttachment';
import { buildPromptContextSnapshot, hashPromptPart, type PromptContextSnapshot } from '../promptContextSnapshot';
import { initializeModelPrivacy, protectModel, redactOpenAIChatAssistantFields, type ModelPrivacyBridge } from '../modelPrivacy';
import { normalizeAiToolOutputMaxChars } from '../../../../domain/aiToolOutputLimit';

export function drainPendingRemoteScreenImagesIntoMessages(
  messages: ModelMessage[],
  pendingScreenImages: PendingRemoteScreenImage[],
): { messages: ModelMessage[]; didInject: boolean } {
  if (!pendingScreenImages.length) {
    return { messages, didInject: false };
  }
  const drained = pendingScreenImages.splice(0, pendingScreenImages.length);
  const injected: ModelMessage[] = drained.map((img) => {
    const details = [
      `sessionId=${img.sessionId}`,
      img.protocol ? `protocol=${img.protocol}` : undefined,
      img.hostLabel ? `host=${img.hostLabel}` : undefined,
      `resolution=${img.width}x${img.height}`,
      `natural=${img.naturalWidth}x${img.naturalHeight}`,
      img.crop ? `crop=${img.crop.x},${img.crop.y},${img.crop.width}x${img.crop.height}` : undefined,
      `capturedAt=${img.capturedAt}`,
    ].filter(Boolean).join(', ');
    return {
      role: 'user',
      content: [
        {
          type: 'text',
          text: `${SYNTHETIC_REMOTE_SCREEN_MARKER} ${details}]`,
        },
        {
          type: 'file',
          data: img.base64Data,
          mediaType: img.mediaType,
          filename: img.mediaType === 'image/png' ? 'remote-screen.png' : 'remote-screen.jpg',
        },
      ],
    };
  });
  return {
    messages: [...messages, ...injected],
    didInject: true,
  };
}

// Appending the live turn can evict old messages while a summary is in flight.
// Only accept a trimmed prefix plus appends, never a rewritten transcript.
function alignCompaction(
  session: AISession,
  latest: AISession,
  compaction: AISessionContextCompaction,
): AISessionContextCompaction | undefined {
  if (latest === session) return compaction;
  if ((session.contextCompaction?.summary ?? '') !== (latest.contextCompaction?.summary ?? '')
    || session.historyReset?.id !== latest.historyReset?.id) return;
  const history = session.messages;
  const last = latest.messages.findIndex(m => m.id === history.at(-1)?.id);
  if (last < 0 || last >= history.length) return;
  let dropped = history.length - last - 1;
  let count = compaction.compactedMessageCount;
  let index = 0;
  for (const [i, message] of history.entries()) {
    if (dropped > 0 && message.role !== 'system') {
      if (i < compaction.compactedMessageCount) count--;
      else if (message.role === 'user') return; // The newer history limit retained an uncovered request.
      dropped--;
      continue;
    }
    const next = latest.messages[index++];
    if (message.id !== next?.id || message.updatedAt !== next.updatedAt || message.content !== next.content) return;
  }
  return { ...compaction, compactedMessageCount: count };
}

export class CattyTurnDriver implements TurnDriver {
  readonly backend = 'catty' as const;

  async run(input: import('./types').TurnInput, ctx: TurnDriverContext): Promise<void> {
    if (input.backend !== 'catty') {
      throw new Error('CattyTurnDriver received non-catty input');
    }
    await runCattyTurn(input, ctx);
  }

  abort(): void {
    // Abort is handled via AbortSignal on the turn input.
  }
}

async function runCattyTurn(input: CattyTurnInput, ctx: TurnDriverContext): Promise<void> {
  const {
    chatSessionId: sessionId,
    userText: trimmed,
    signal,
    currentSession,
    assistantMsgId,
    context,
    attachments,
    maxIterations,
    bridge,
    ui,
  } = input;

  const netcattyBridge = (bridge ?? getNetcattyBridge()) as NonNullable<ReturnType<typeof getNetcattyBridge>>;
  const privacy = await initializeModelPrivacy(netcattyBridge as ModelPrivacyBridge, sessionId);
  const toolOutputTempBridge = netcattyBridge as typeof netcattyBridge & {
    getToolOutputPersistenceStatus?: () => Promise<{ durable: boolean; reason?: string }>;
    writeToolOutputTemp?: (
      record: import('../toolOutputStore').PersistedToolOutputRecord,
      content: string,
    ) => Promise<{ ok: boolean; path?: string; error?: string }>;
    restoreToolOutputTemp?: (
      handleId: string,
      chatSessionId: string,
    ) => Promise<{ path: string; record: import('../toolOutputStore').PersistedToolOutputRecord } | null>;
    readToolOutputTemp?: (
      path: string,
      request: import('../toolOutputStore').ReadToolOutputInput,
    ) => Promise<Omit<import('../toolOutputStore').ToolOutputReadResult, 'handleId' | 'storedChars' | 'sourceTruncated'> | null>;
    deleteToolOutputTemp?: (path: string) => Promise<{ ok: boolean }>;
    deleteChatToolOutputsTemp?: (chatSessionId: string) => Promise<{ deletedCount: number }>;
    deleteTerminalToolOutputsTemp?: (
      chatSessionId: string,
      terminalSessionId: string,
    ) => Promise<{ deletedCount: number }>;
  };
  const persistenceStatus = await toolOutputTempBridge.getToolOutputPersistenceStatus?.()
    .catch(() => ({ durable: false }));
  if (
    toolOutputTempBridge.writeToolOutputTemp
    && toolOutputTempBridge.readToolOutputTemp
    && toolOutputTempBridge.deleteToolOutputTemp
  ) {
    ctx.toolOutputStore.setPersistence?.({
      write: async (record, content) => {
        if (!persistenceStatus?.durable) {
          throw new Error(persistenceStatus?.reason || 'Secure local storage is unavailable.');
        }
        const result = await toolOutputTempBridge.writeToolOutputTemp!(record, content);
        if (!result.ok || !result.path) {
          throw new Error(result.error || 'Unable to persist tool output.');
        }
        return result.path;
      },
      restore: persistenceStatus?.durable && toolOutputTempBridge.restoreToolOutputTemp
        ? (handleId, chatSessionId) => toolOutputTempBridge.restoreToolOutputTemp!(handleId, chatSessionId)
        : undefined,
      read: (path, request) => toolOutputTempBridge.readToolOutputTemp!(path, request),
      delete: async path => {
        await toolOutputTempBridge.deleteToolOutputTemp!(path);
      },
      deleteSession: toolOutputTempBridge.deleteChatToolOutputsTemp
        ? async chatSessionId => {
          await toolOutputTempBridge.deleteChatToolOutputsTemp!(chatSessionId);
        }
        : undefined,
      deleteTerminalSession: toolOutputTempBridge.deleteTerminalToolOutputsTemp
        ? async (chatSessionId, terminalSessionId) => {
          await toolOutputTempBridge.deleteTerminalToolOutputsTemp!(chatSessionId, terminalSessionId);
        }
        : undefined,
      deleteTerminalEverywhere: toolOutputTempBridge.deleteTerminalToolOutputsEverywhereTemp
        ? async terminalSessionId => {
          await toolOutputTempBridge.deleteTerminalToolOutputsEverywhereTemp!(terminalSessionId);
        }
        : undefined,
    });
  } else {
    ctx.toolOutputStore.setPersistence?.(undefined);
  }
  await clearChatSessionCancelled(sessionId, netcattyBridge);
  if (netcattyBridge.aiMcpUpdateSessions) {
    await netcattyBridge.aiMcpUpdateSessions(context.terminalSessions, sessionId);
  }
  const files = attachments?.filter(attachment => !isInlineTextAttachment(attachment));
  if (files?.length && netcattyBridge.aiMcpUpdateAttachments) {
    await netcattyBridge.aiMcpUpdateAttachments(files, sessionId);
  }
  const userSkillsContext = context.delegated ? '' : await resolveUserSkillsContext(
    netcattyBridge,
    trimmed,
    context.selectedUserSkillSlugs,
  );
  const getExecutorContext = context.getExecutorContext ?? (() => ({
    sessions: context.terminalSessions,
    workspaceId: context.scopeType === 'workspace' ? context.scopeTargetId : undefined,
    workspaceName: context.scopeType === 'workspace' ? context.scopeLabel : undefined,
  }));
  const activeModelId = context.activeModelId || context.activeProvider?.defaultModel || '';
  const providerStyle = context.activeProvider
    ? resolveProviderStyle(context.activeProvider, activeModelId)
    : 'openai';
  const openAIApi = context.activeProvider
    ? resolveOpenAIApi(context.activeProvider, activeModelId)
    : 'chat';
  const supportsMultimodalToolResult =
    providerStyle === 'anthropic'
    || providerStyle === 'google'
    || (providerStyle === 'openai' && openAIApi === 'responses');
  const modelVisionSupport = resolveModelVisionSupport({
    providerId: context.activeProvider?.providerId,
    modelId: activeModelId,
  });

  const toolOutputMaxChars = normalizeAiToolOutputMaxChars(context.toolOutputMaxChars);
  const resolvedWindow = resolveContextWindowWithSource({
    provider: context.activeProvider,
    modelId: activeModelId,
  });
  const contextWindow = resolvedWindow.contextWindow;
  const toolsBundle = createCattyToolsFromCatalog(
    netcattyBridge,
    getExecutorContext,
    context.commandBlocklist,
    context.globalPermissionMode,
    context.webSearchConfig ?? undefined,
    sessionId,
    ctx.toolOutputStore,
    ctx.toolResultDedup,
    {
      agentKind: context.agentKind,
      allowedCapabilityIds: context.allowedCapabilityIds,
      toolOutputMaxChars,
      contextWindow,
      supportsMultimodalToolResult,
      modelVisionSupport,
      activeModelId,
      pluginTools: context.pluginContext?.tools,
    },
  );
  const { tools } = toolsBundle;

  const systemPrompt = buildSystemPrompt({
    scopeType: context.scopeType,
    scopeLabel: context.scopeLabel,
    hosts: context.terminalSessions,
    permissionMode: context.globalPermissionMode,
    webSearchEnabled: isWebSearchReady(context.webSearchConfig),
    userSkillsContext,
    pluginContext: context.pluginContext,
  });

  if (!context.activeProvider) {
    ui.reportStreamError(sessionId, signal, 'No AI provider configured. Please configure a provider in Settings → AI.');
    return;
  }
  const promptContext = buildPromptContextSnapshot({
    agentKind: context.agentKind,
    providerId: context.activeProvider.providerId,
    modelId: activeModelId,
    permissionMode: context.permissionMode ?? context.globalPermissionMode,
    scopeType: context.scopeType,
    scopeLabel: context.scopeLabel,
    toolNames: Object.keys(tools),
    selectedSkillSlugs: context.selectedUserSkillSlugs,
    systemPrompt,
    webSearchEnabled: isWebSearchReady(context.webSearchConfig),
    hostSessionIds: context.terminalSessions.map(session => session.sessionId),
  });
  ctx.emit({
    id: `context-snapshot-${ctx.turnId}`,
    type: 'context_snapshot',
    snapshot: promptContext,
  } as import('../types').AgentEvent);
  const continuationContext = createContinuationContext(
    context.activeProvider.id,
    context.activeProvider.providerId,
    activeModelId,
    resolveProviderStyle(context.activeProvider, activeModelId) === 'openai'
      && resolveOpenAIApi(context.activeProvider, activeModelId) === 'responses',
  );

  ui.setStreamingForScope(sessionId, true);

  try {
    const openAIChatAssistantFieldsByMessage = new Map<ModelMessage, OpenAIChatAssistantFields | undefined>();
    const allowStripSignedThinking = providerAllowsAnthropicSignedThinkingRemoval(
      context.activeProvider,
      activeModelId,
    );

    const buildSdkMessages = (
      allMessages: import('../../types').ChatMessage[],
      includeCurrentUserMessage: boolean,
      sessionContextCompaction = currentSession?.contextCompaction,
      uiEndIndices?: Array<number | undefined>,
      replayCurrentUser = false,
    ) => buildCattySdkMessages({
      allMessages,
      contextCompaction: sessionContextCompaction,
      includeCurrentUserMessage,
      trimmed,
      replayCurrentUser,
      currentInputBudget: { maxTokens: Math.max(0, stepBudget.inputTokenLimit - stepBudget.reservedTokens), providerId },
      attachments: includeCurrentUserMessage || replayCurrentUser ? attachments : undefined,
      continuationContext,
      chatSessionId: sessionId,
      toolOutputStore: ctx.toolOutputStore,
      fieldsByMessage: openAIChatAssistantFieldsByMessage,
      allowStripAnthropicSignedThinking: allowStripSignedThinking,
      uiEndIndices,
    });

    const responseIdleTimeoutSeconds = normalizeResponseIdleTimeoutSeconds(
      context.responseIdleTimeout ?? Number.NaN,
    );
    const responseIdleTimeoutMs = responseIdleTimeoutSeconds * 1000;

    let model;
    try {
      model = protectModel(createModelFromConfig(
        {
          ...context.activeProvider,
          defaultModel: activeModelId,
        },
        {
          getOpenAIChatAssistantFields: () => continuationContext.openAIChatAssistantFields,
          transformOpenAIChatAssistantFields: privacy
            ? fields => redactOpenAIChatAssistantFields(fields, privacy)
            : undefined,
          streamIdleTimeoutMs: responseIdleTimeoutMs,
          nonStreamingTimeoutMs: context.delegated ? undefined : buildCattyCompactionTimeout(),
          chatSessionId: sessionId,
          requestIdPrefix: context.delegated && context.delegationTag
            ? `agent-model_${sessionId.slice('plugin-agent:'.length)}_${context.delegationTag}_` : undefined,
        },
      ), privacy, {
        // Compaction can run before prepareMessagesForStream selects replay
        // fields. Include built history plus freshly captured live fields.
        getOpenAIChatAssistantFields: () => [
          ...openAIChatAssistantFieldsByMessage.values(),
          ...continuationContext.openAIChatAssistantFields,
        ],
      });
    } catch (e) {
      if (context.delegated) console.error('[Plugin Agent] Model setup unavailable');
      else console.error('[Catty] Model creation failed:', e);
      ui.reportStreamError(sessionId, signal, `Model creation failed: ${e instanceof Error ? e.message : String(e)}`);
      return;
    }

    const maxOutputTokens = context.activeProvider.advancedParams?.maxTokens ?? DEFAULT_MAX_OUTPUT_TOKENS;
    const reasoningProviderOptions = applyResponsesApiStatelessStoreOption(
      context.activeProvider,
      buildCattyReasoningProviderOptions(
        context.activeProvider,
        resolveEffectiveCattyReasoningEffort(
          context.reasoningEffort,
          context.activeProvider?.advancedParams?.reasoningEffort,
        ),
        activeModelId,
      ),
      activeModelId,
    );
    const preserveStatelessResponsesReasoning = reasoningProviderOptions?.openai?.store === false;
    // Anthropic-compatible providers validate signed thinking blocks: every
    // content[type=thinking] block (with its signature) captured on prior
    // assistant turns must be echoed back verbatim on subsequent requests that
    // carry tools, or the API rejects the turn with "The `content[].thinking`
    // in the thinking mode must be passed back to the API" (DeepSeek's
    // Anthropic-format endpoint is strict about this even for earlier turns).
    // Keep the reasoning parts buildCattySdkMessages replayed instead of
    // pruning them like generic Chat Completions histories.
    const preserveAnthropicThinkingReplay = resolveProviderStyle(context.activeProvider, activeModelId) === 'anthropic';
    // allowStripSignedThinking computed once above (DeepSeek must keep signed thinking).
    const preserveReasoningForStream = preserveStatelessResponsesReasoning || preserveAnthropicThinkingReplay;
    const reasoningReserveTokens = estimateReasoningOutputReserve(reasoningProviderOptions);
    // Fold thinking budget into compaction maxOutput only. reservedTokens is
    // added to estimated input separately, so adding the budget there too
    // would count the same 10k/20k twice.
    const compactionMaxOutputTokens = maxOutputTokens + reasoningReserveTokens;
    const providerId = context.activeProvider.providerId;
    const toolDefinitions = await resolveToolDefinitionsForBudget(tools);
    const rawFixedTokens = computeTotalInputTokens({ messages: [], providerId, systemPrompt, toolDefinitions });
    const promptKey = JSON.stringify([
      context.activeProvider.id, hashPromptPart(context.activeProvider.baseURL ?? ''), providerId, activeModelId, providerStyle, openAIApi, contextWindow,
      promptContext.systemPromptHash, hashPromptPart(JSON.stringify(toolDefinitions)),
    ]);
    // A matching complete prompt is an upper bound on its fixed portion.
    // Apply the same correction to the pre-turn, tool step and dispatch checks.
    const bound = ctx.sessionStateStore.get(sessionId).promptInputBound;
    const fixedTokens = bound?.key === promptKey ? Math.min(rawFixedTokens, bound.tokens) : rawFixedTokens;
    const budget = { contextWindow, maxOutputTokens: compactionMaxOutputTokens, providerId, fixedTokens };
    const additiveReasoningTokens = preserveAnthropicThinkingReplay ? reasoningReserveTokens : 0;
    const stepBudget = computeStepBudget({
      ...budget, maxOutputTokens: compactionMaxOutputTokens - additiveReasoningTokens, additiveReasoningTokens,
    });
    const { reservedTokens: fixedHistoryReserve } = computeHistoryBudget(budget);
    const continuationTokens = (fields: Array<OpenAIChatAssistantFields | undefined>) =>
      estimateUnknownTokens(fields.filter(Boolean), providerId);

    const prepareMessagesForStream = (messages: ModelMessage[]): ModelMessage[] => {
      const pruned = prepareCattyMessagesForStream(messages, {
        preserveReasoning: preserveReasoningForStream,
      });
      continuationContext.openAIChatAssistantFields = collectOpenAIChatAssistantFieldsForMessages(
        pruned,
        openAIChatAssistantFieldsByMessage,
      );
      return pruned;
    };

    const uiMessages = currentSession?.messages ?? [];
    // Restore the legacy session hint for existing observers. Prompt assembly
    // and compaction use the actual requests, including short instructions.
    if (!ctx.sessionStateStore.get(sessionId).userGoal) {
      ctx.sessionStateStore.mergeFromUserGoal(sessionId, extractLatestUserGoal(uiMessages, sessionId));
    }
    const sdkUiEndIndices: Array<number | undefined> = [];
    const persistSummary = (next: AISessionContextCompaction, source = currentSession) => {
      if (!source || signal.aborted || !ui.persistContextCompaction) return;
      const latest = ui.getLatestSession ? ui.getLatestSession(sessionId) : source;
      if (!latest) return;
      const aligned = alignCompaction(source, latest, next);
      if (aligned) ui.persistContextCompaction(sessionId, aligned);
    };
    let historySource = currentSession;
    let userExcerpts = currentSession?.contextCompaction?.userExcerpts;
    // SDK pruning can clone an assistant message when filtering reasoning.
    // A symbol survives object spread without entering the serialized prompt.
    const historyIndex = Symbol('historyIndex');
    const buildStreamHistory = (session: AISession | undefined, includeCurrent: boolean) => {
      const messages = buildSdkMessages(
        session?.messages ?? [], includeCurrent, session?.contextCompaction, sdkUiEndIndices, !includeCurrent,
      );
      historySource = session;
      userExcerpts = session?.contextCompaction?.userExcerpts;
      messages.forEach((message, index) => Object.assign(message, { [historyIndex]: index }));
      return messages;
    };
    const compactMessages = async (
      messages: ModelMessage[],
      trigger: ContextPrepareTrigger,
      protectRecentMessages?: number,
    ) => {
      const pendingHandles = ctx.toolOutputStore.listPendingHandles(sessionId);
      const sessionStateText = ctx.sessionStateStore.toReinjectionText(sessionId, { includeUserGoal: false });
      const result = await compactCattyMessages({
        messages,
        sessionId,
        chatSessionId: sessionId,
        provider: context.activeProvider,
        modelId: activeModelId || context.activeProvider?.defaultModel,
        previousUserExcerpts: userExcerpts,
        // Match step zero's available message space, even when the soft
        // threshold discounts an unusually large tool catalog.
        postCompactionInputLimit: stepBudget.inputTokenLimit - stepBudget.reservedTokens + fixedHistoryReserve,
        reservedTokens: () => fixedHistoryReserve + continuationTokens(
          collectOpenAIChatAssistantFieldsForMessages(messages, openAIChatAssistantFieldsByMessage),
        ),
        maxOutputTokens: compactionMaxOutputTokens,
        model,
        toolOutputStore: ctx.toolOutputStore,
        sessionStateStore: ctx.sessionStateStore,
        abortSignal: signal,
        trigger,
        force: trigger !== 'pre-turn',
        compressForRequestTooLargeRetry: trigger === '413-retry',
        maxToolResultChars: trigger === '413-retry' ? undefined : toolOutputMaxChars,
        protectRecentMessages,
        onCompactionStart: (trigger) => {
          ctx.emit({
            id: `compaction-start-${Date.now()}`,
            type: 'compaction_start',
            sessionId,
            chatSessionId: sessionId,
            backend: 'catty',
            timestamp: Date.now(),
            trigger,
          } as import('../types').AgentEvent);
        },
        onCompaction: (trace) => {
          ctx.emit({
            id: `compaction-${Date.now()}`,
            type: 'compaction',
            trace,
          } as import('../types').AgentEvent);
          if (trigger === '413-retry' && trace.did413Fallback) {
            console.warn('[Catty] Request content compressed after forced context compaction.');
          }
        },
        reinjection: {
          permissionMode: context.permissionMode ?? context.globalPermissionMode,
          sessionStateText,
          sessionScopeSummary: pendingHandles.length
            ? `Pending tool output handles: ${pendingHandles.map(h => h.id).join(', ')}`
            : undefined,
        },
      });
      if (result.summary) userExcerpts = result.userExcerpts;
      if (trigger !== 'force' && result.summary && result.compactedCount && historySource) {
        // Only advance through a prefix that still maps to the original UI
        // transcript. Tool steps can prune or replace earlier SDK messages.
        const count = result.compactedCount;
        const covered = messages.slice(0, count);
        if (covered.length === count && covered.every((message, i) => message[historyIndex] === i)) {
          const compactedMessageCount = resolvePersistedAutoCompactionBoundary({
            uiMessages: historySource.messages,
            sdkUiEndIndices,
            compactedSdkMessageCount: count,
            integrityAdjusted: result.integrityAdjusted,
          });
          if (compactedMessageCount != null && compactedMessageCount > (historySource.contextCompaction?.compactedMessageCount ?? 0)) {
            persistSummary({ summary: result.summary, userExcerpts, compactedMessageCount }, historySource);
          }
        }
      }
      return result;
    };

    const emitContextSnapshot = (
      messages: ModelMessage[],
      metadata?: Pick<PromptContextSnapshot,
        'pending' | 'stepNumber' | 'callId' | 'reportedInputTokens' | 'estimatedInputTokens' | 'rawInputEstimate' | 'contextDeltaTokens'>,
    ) => {
      ctx.emit({
        id: `context-snapshot-${Date.now()}-${ctx.turnId}`,
        type: 'context_snapshot',
        snapshot: {
          ...promptContext,
          ...metadata,
          contextWindow,
          contextWindowSource: resolvedWindow.source,
          providerConfigId: context.activeProvider?.id,
          estimatedInputTokens: metadata?.estimatedInputTokens ?? computeTotalInputTokens({
            messages,
            providerId,
            reservedTokens: fixedTokens + continuationTokens(continuationContext.openAIChatAssistantFields),
          }),
        },
      } as import('../types').AgentEvent);
    };

    const priorCompactedCount = Math.min(
      uiMessages.length,
      Math.max(0, currentSession?.contextCompaction?.compactedMessageCount ?? 0),
    );
    if (context.forceCompaction) {
      // Persist a tool-safe UI-message boundary and summarize only that head
      // slice so the durable compact coordinate system matches buildCattySdkMessages.
      const compactedMessageCount = findAdaptiveChatMessageCompactionSplitIndex(
        uiMessages,
        DEFAULT_PROTECT_RECENT_MESSAGES,
        priorCompactedCount,
      );
      if (compactedMessageCount <= priorCompactedCount) {
        emitContextSnapshot(prepareMessagesForStream(buildSdkMessages(uiMessages, false)));
        return;
      }

      const headSdkMessages = buildSdkMessages(
        uiMessages.slice(0, compactedMessageCount),
        false,
        currentSession?.contextCompaction,
      );
      // Summarize the entire head. The protected tail lives in UI messages.
      const compacted = await compactMessages(headSdkMessages, 'force', 0);
      if (compacted.summary) {
        const nextCompaction = {
          summary: compacted.summary,
          userExcerpts: compacted.userExcerpts,
          compactedMessageCount,
        };
        persistSummary(nextCompaction);
        emitContextSnapshot(prepareMessagesForStream(
          buildSdkMessages(uiMessages, false, nextCompaction),
        ));
      } else {
        // Non-durable outcome: keep the meter honest (full current context).
        emitContextSnapshot(prepareMessagesForStream(buildSdkMessages(uiMessages, false)));
      }
      return;
    }

    let messagesForStream = buildStreamHistory(currentSession, true);
    // The final SDK message is the pending user request. Check it before
    // spending a summary call on history that cannot make it fit.
    const minOutputTokens = Math.max(openAIApi === 'responses' ? 16 : 1, Math.min(256, maxOutputTokens));
    const currentInput = compressMessagesForRequestTooLargeRetry(messagesForStream.slice(-1), {
      preserveAttachments: true,
    }).messages;
    const minimum = resolveRequestOutputBudget({
      contextWindow,
      inputTokens: computeTotalInputTokens({ messages: currentInput, providerId, reservedTokens: stepBudget.reservedTokens }),
      reasoningReserveTokens: additiveReasoningTokens,
    });
    if (minimum.availableOutputTokens < minOutputTokens) throw new CattyContextBudgetError(false);
    messagesForStream = (await compactMessages(messagesForStream, 'pre-turn')).messages;
    messagesForStream = prepareMessagesForStream(messagesForStream);

    const runtimeContext = createInitialCattyRuntimeContext({
      agentKind: context.agentKind,
      delegated: context.delegated,
      chatSessionId: sessionId,
      turnId: ctx.turnId,
      providerId: context.activeProvider?.providerId,
      modelId: activeModelId,
      permissionMode: context.permissionMode ?? context.globalPermissionMode,
      scopeType: context.scopeType,
      scopeLabel: context.scopeLabel,
      userGoal: extractLatestUserRequest(messagesForStream, sessionId),
      promptContext,
      toolOutputMaxChars,
    });
    const commandTimeoutSeconds =
      Number.isFinite(context.commandTimeout) && context.commandTimeout > 0
        ? normalizeCommandTimeoutSeconds(context.commandTimeout)
        : undefined;
    const commandTimeoutMs =
      commandTimeoutSeconds != null
        ? commandTimeoutSeconds * 1000
        : undefined;

    let lastAttempt: { messages: ModelMessage[]; continuationTokens: number } | undefined;
    let retryLimit: { unit: 'tokens' | 'bytes'; size: number; error: unknown } | undefined;
    const payloadBytes = (messages: ModelMessage[]) => new TextEncoder().encode(JSON.stringify(messages)).byteLength;
    let publishInterruptedStep: (() => void) | undefined;
    const runStream = async (streamMessages: ModelMessage[], streamAssistantMsgId: string) => {
      // A retry replaces the earlier attempt. Publish only the final result.
      publishInterruptedStep = undefined;
      // SDK 7 omits request.messages by default. Retain only the prepared
      // prefix for this stream, never a copy of the conversation in the trace.
      let pending: {
        stepNumber: number;
        messages: ModelMessage[];
        estimatedInputTokens: number;
        rawInputEstimate: number;
        continuationTokens: number;
      } | undefined;
      let measured: { messages: ModelMessage[]; inputTokens: number; continuationTokens: number } | undefined;

      await processCattyStream({
        streamSessionId: sessionId,
        model,
        providerConfig: context.activeProvider,
        systemPrompt,
        toolsBundle,
        sdkMessages: streamMessages,
        signal,
        currentAssistantMsgId: streamAssistantMsgId,
        maxIterations,
        advancedParams: context.activeProvider?.advancedParams,
        reasoningProviderOptions,
        continuationContext,
        turnId: ctx.turnId,
        commandTimeoutMs,
        responseIdleTimeoutMs,
        runtimeContext,
        onLastStepText: (stepNumber, text) => {
          if (pending?.stepNumber !== stepNumber) return;
          const { messages, estimatedInputTokens, rawInputEstimate } = pending;
          // Partial answers are replayed next turn. Update the meter once
          // without recording an estimated reply as billable usage.
          publishInterruptedStep = () => emitContextSnapshot(messages, {
            stepNumber, estimatedInputTokens, rawInputEstimate,
            contextDeltaTokens: estimateTextTokens(text, providerId),
          });
        },
        onAgentEvent: (event) => {
          ctx.emit(event);
          if (event.type !== 'step_end' || pending?.stepNumber !== event.stepNumber) return;
          if (event.finishReason === 'error' || signal.aborted) return;
          const { messages, estimatedInputTokens, rawInputEstimate, continuationTokens } = pending;
          pending = undefined;
          publishInterruptedStep = undefined;
          const { stepNumber, callId, promptTokens } = event;
          // Per-step promptTokens already includes cached input. Turn totals
          // count shared prefixes repeatedly and belong only in usage stats.
          measured = Number.isSafeInteger(promptTokens) && promptTokens > 0
            ? { messages, inputTokens: promptTokens, continuationTokens }
            : undefined;
          if (stepNumber === 0 && measured && promptTokens < fixedTokens) {
            ctx.sessionStateStore.observePromptInput(sessionId, promptKey, promptTokens);
          }
          emitContextSnapshot(messages, {
            stepNumber, callId, estimatedInputTokens, reportedInputTokens: measured?.inputTokens,
            rawInputEstimate, contextDeltaTokens: event.contextDeltaTokens,
          });
        },
        prepareStep: async ({ stepNumber, messages, runtimeContext: stepRuntimeContext }) => {
          rememberLiveOpenAIChatAssistantFields(messages, continuationContext.openAIChatAssistantFields,
            openAIChatAssistantFieldsByMessage);
          const fieldTokens = continuationTokens(continuationContext.openAIChatAssistantFields);
          const previousRequest = measured && {
            messages: measured.messages,
            inputTokens: measured.inputTokens,
            additionalTokens: Math.max(0, fieldTokens - measured.continuationTokens),
          };
          const drainedScreens = drainPendingRemoteScreenImagesIntoMessages(
            messages,
            toolsBundle.pendingScreenImages,
          );
          const stepInput: PrepareStepContextInput = {
            messages: drainedScreens.messages,
            stepNumber,
            sessionId,
            chatSessionId: sessionId,
            providerId: context.activeProvider?.providerId,
            modelId: activeModelId,
            contextWindow,
            reservedTokens: stepBudget.reservedTokens + fieldTokens,
            previousRequest,
            maxOutputTokens: compactionMaxOutputTokens,
            inputTokenLimit: stepBudget.inputTokenLimit,
            toolOutputStore: ctx.toolOutputStore,
            toolOutputMaxChars,
            runtimeContext: stepRuntimeContext,
            onEvent: (event) => ctx.emit(event),
          };
          let prepared = await prepareStepContext({ ...stepInput, deferHistoryPruning: stepNumber > 0 });
          if (prepared.protectedTailSize != null) {
            // A receipt can expose pressure the pre-turn estimate missed.
            // Summarize all earlier turns once, retaining this entire tool loop.
            const compacted = await compactMessages(stepInput.messages, 'step', prepared.protectedTailSize);
            const retainedFields = collectOpenAIChatAssistantFieldsForMessages(
              compacted.messages, openAIChatAssistantFieldsByMessage,
            );
            prepared = await prepareStepContext({
              ...stepInput,
              messages: compacted.messages,
              reservedTokens: stepBudget.reservedTokens + continuationTokens(retainedFields),
              previousRequest: undefined,
              runtimeContext: { ...stepRuntimeContext, lastCompaction: compacted.trace, lastStepAdjusted: true },
            });
            prepared.didAdjust = true;
          }
          // Prefix-mutating step prep (tool_result compress/prune/budget head-prune)
          // invalidates Anthropic preserved-thinking signatures on the retained
          // tail (#4073). Strip signed reasoning when we know the prefix changed.
          let stepMessages = prepared.messages;
          if (preserveAnthropicThinkingReplay && prepared.didAdjust && allowStripSignedThinking) {
            const stripped = stripAnthropicSignedReasoningParts(stepMessages);
            if (stripped.didStrip) {
              console.warn('[Catty] Stripped Anthropic signed thinking after step context mutate (#4073)');
              stepMessages = stripped.messages;
            }
          }
          // Never replace the step prompt with [] (#4102). Prefer the SDK's
          // pre-prepare messages over an emptied prepareStepContext result.
          if (stepMessages.length === 0 && messages.length > 0) {
            console.warn('[Catty] prepareStep produced empty messages; keeping prior step messages (#4102)');
            stepMessages = messages;
          }
          continuationContext.openAIChatAssistantFields = collectOpenAIChatAssistantFieldsForMessages(
            stepMessages, openAIChatAssistantFieldsByMessage,
          );
          const retainedTokens = continuationTokens(continuationContext.openAIChatAssistantFields);
          const estimate = (fixed: number) => computeTotalInputTokens({
            messages: stepMessages,
            providerId,
            reservedTokens: fixed + retainedTokens,
            previousRequest,
          });
          const estimatedInputTokens = estimate(fixedTokens);
          const outputBudget = resolveRequestOutputBudget({
            contextWindow,
            inputTokens: stepBudget.reservedTokens === fixedTokens
              ? estimatedInputTokens : estimate(stepBudget.reservedTokens),
            configuredMaxOutputTokens: context.activeProvider?.advancedParams?.maxTokens,
            reasoningReserveTokens: additiveReasoningTokens,
          });
          // A retry starts a new SDK stream and loses its previous receipt.
          // Never treat an unchanged or larger prompt as newly available space.
          lastAttempt = { messages: stepMessages, continuationTokens: retainedTokens };
          if (stepNumber === 0 && retryLimit) {
            const size = retryLimit.unit === 'bytes' ? payloadBytes(stepMessages) : estimatedInputTokens;
            if (size >= retryLimit.size) throw retryLimit.error;
          }
          if (outputBudget.availableOutputTokens < minOutputTokens) {
            throw new CattyContextBudgetError(stepNumber > 0);
          }
          // Relays may drop the cap. Local checks above run even when it is absent.
          const dynamicMaxOutputTokens = outputBudget.maxOutputTokens != null
            && outputBudget.maxOutputTokens >= minOutputTokens
            && outputBudget.maxOutputTokens < (context.activeProvider?.advancedParams?.maxTokens ?? Number.MAX_SAFE_INTEGER)
            ? outputBudget.maxOutputTokens
            : undefined;
          // The budget estimate can already include a receipt. Keep a consistent
          // local estimate for measuring history changes between receipts.
          const messageTokens = stepMessages === prepared.messages
            ? prepared.estimatedMessageTokens
            : estimateModelMessagesTokens(stepMessages, providerId);
          pending = {
            ...lastAttempt, stepNumber, estimatedInputTokens,
            rawInputEstimate: rawFixedTokens + retainedTokens + messageTokens,
          };
          emitContextSnapshot(stepMessages, { pending: true, stepNumber, estimatedInputTokens });
          return {
            messages: stepMessages,
            runtimeContext: prepared.runtimeContext,
            maxOutputTokens: dynamicMaxOutputTokens,
          };
        },
        ui: {
          addMessageToSession: ui.addMessageToSession,
          updateMessageById: ui.updateMessageById,
        },
      });
    };

    try {
      await runStream(messagesForStream, assistantMsgId);
    } catch (streamErr) {
      if (signal.aborted) {
        throw streamErr;
      }

      // Local checks run after pruning and must not delete attachments or
      // create another request when the required input alone cannot fit.
      const tokenOverflow = streamErr instanceof CattyContextBudgetError;
      if (tokenOverflow && !streamErr.cause) throw streamErr;
      if (tokenOverflow || isRequestTooLargeError(streamErr)) {
        if (context.delegated) console.warn('[Plugin Agent] Context compaction requested');
        else if (tokenOverflow) console.warn('[Catty] Context budget exhausted; compacting once.');
        else console.warn('[Catty] Request hit HTTP 413; forcing context compaction and retrying once.', streamErr);
        const hadToolProgress = hadToolProgressBeforeRequestTooLarge(streamErr);
        let retryBaseMessages = lastAttempt?.messages ?? messagesForStream;
        if (tokenOverflow && lastAttempt) {
          const size = computeTotalInputTokens({
            messages: lastAttempt.messages,
            providerId,
            reservedTokens: fixedTokens + lastAttempt.continuationTokens,
          });
          retryLimit = { unit: 'tokens', size, error: streamErr };
        } else if (!tokenOverflow) {
          retryLimit = { unit: 'bytes', size: payloadBytes(retryBaseMessages), error: streamErr };
        }
        let retryAssistantMsgId = assistantMsgId;
        let preservedWriteFingerprints: string[] = [];
        if (hadToolProgress) {
          const latestSession = ui.getLatestSession?.(sessionId);
          if (latestSession) {
            preservedWriteFingerprints = collectPreservedTerminalWriteFingerprints(
              latestSession.messages,
              assistantMsgId,
              sessionId,
            );
            retryBaseMessages = buildStreamHistory(latestSession, false);
          }
          retryAssistantMsgId = generateId();
          ui.addMessageToSession(sessionId, {
            id: retryAssistantMsgId,
            role: 'assistant',
            content: '',
            timestamp: Date.now(),
            model: activeModelId || context.activeProvider?.defaultModel || '',
            providerId: context.activeProvider?.providerId,
          });
        } else {
          ui.updateMessageById(sessionId, assistantMsgId, msg => ({
            ...msg,
            content: '',
            thinking: undefined,
            thinkingDurationMs: undefined,
            providerContinuation: undefined,
            toolCalls: undefined,
            errorInfo: undefined,
            executionStatus: undefined,
            pendingApproval: undefined,
          }));
        }
        ctx.toolResultDedup.enableWriteReplay(preservedWriteFingerprints);
        const retry = await compactMessages(retryBaseMessages, tokenOverflow ? 'step' : '413-retry');
        const retryMessages = prepareMessagesForStream(retry.messages);
        await runStream(retryMessages, retryAssistantMsgId);
      } else if (
        preserveAnthropicThinkingReplay
        && isInvalidAnthropicThinkingSignatureError(streamErr)
      ) {
        // Once per turn: strip signed thinking and retry. Nested failure throws
        // to the outer catch (no loop). Mirror the 413 progress-aware path so
        // completed tool calls/results are retained and write replay is enabled
        // (#4074 P1) instead of clearing the initial assistant and restarting.
        console.warn(
          '[Catty] Anthropic thinking signature invalid after prefix mutate; stripping signed reasoning and retrying once (#4073).',
          streamErr,
        );
        const hadToolProgress = hadToolProgressBeforeRequestTooLarge(streamErr);
        let retryBaseMessages = messagesForStream;
        let retryAssistantMsgId = assistantMsgId;
        let preservedWriteFingerprints: string[] = [];
        if (hadToolProgress) {
          const latestSession = ui.getLatestSession?.(sessionId);
          if (latestSession) {
            preservedWriteFingerprints = collectPreservedTerminalWriteFingerprints(
              latestSession.messages,
              assistantMsgId,
              sessionId,
            );
            retryBaseMessages = buildStreamHistory(latestSession, false);
            retryBaseMessages = prepareMessagesForStream(retryBaseMessages);
          }
          retryAssistantMsgId = generateId();
          ui.addMessageToSession(sessionId, {
            id: retryAssistantMsgId,
            role: 'assistant',
            content: '',
            timestamp: Date.now(),
            model: activeModelId || context.activeProvider?.defaultModel || '',
            providerId: context.activeProvider?.providerId,
          });
        } else {
          ui.updateMessageById(sessionId, assistantMsgId, msg => ({
            ...msg,
            content: '',
            thinking: undefined,
            thinkingDurationMs: undefined,
            providerContinuation: undefined,
            toolCalls: undefined,
            errorInfo: undefined,
            executionStatus: undefined,
            pendingApproval: undefined,
          }));
        }
        const stripped = stripAnthropicSignedReasoningParts(retryBaseMessages);
        if (!stripped.didStrip) {
          throw streamErr;
        }
        ctx.toolResultDedup.enableWriteReplay(preservedWriteFingerprints);
        const retryMessages = stripped.messages;
        await runStream(retryMessages, retryAssistantMsgId);
      } else {
        throw streamErr;
      }
    } finally {
      publishInterruptedStep?.();
    }
  } catch (err) {
    if (context.delegated && signal.aborted) return;
    if (context.delegated) console.error('[Plugin Agent] Turn unavailable');
    else console.error('[Catty] streamText error:', err);
    ui.reportStreamError(sessionId, signal, err);
  } finally {
    ui.updateLastMessage(sessionId, msg => msg.statusText ? { ...msg, statusText: '' } : msg);
    ui.setStreamingForScope(sessionId, false);
    context.autoTitleSession(sessionId, context.titleText ?? trimmed);
  }
}

export const cattyTurnDriver = new CattyTurnDriver();
