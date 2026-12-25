import type { ModelMessage } from 'ai';
import type { OpenAIChatAssistantFields } from '../../providerContinuation';
import {
  DEFAULT_PROTECT_RECENT_MESSAGES,
  estimateModelMessagesTokens,
  estimateUnknownTokens,
  findAdaptiveChatMessageCompactionSplitIndex,
  resolveContextWindowWithSource,
} from '../../contextCompaction';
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
import { prepareStepContext, extractLatestUserGoal } from '../contextManager';
import { SYNTHETIC_REMOTE_SCREEN_MARKER } from '../staleContextPruner';
import { resolveModelVisionSupport } from '../../visionCapability';
import {
  compactCattyMessages,
  prepareCattyMessagesForStream,
} from '../cattyRuntime';
import { computeHistoryBudget, computeTotalInputTokens, DEFAULT_MAX_OUTPUT_TOKENS } from '../contextBudget';
import { resolveToolDefinitionsForBudget } from '../toolDefinitionBudget';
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
  collectPreservedTerminalWriteFingerprints,
  createContinuationContext,
  resolvePersistedAutoCompactionBoundary,
} from './cattyMessageBuilder';
import { hadToolProgressBeforeRequestTooLarge, processCattyStream } from './cattyStreamProcessor';
import type { CattyStepSteerPayload, CattyTurnInput, TurnDriver, TurnDriverContext } from './types';
import { fitLargeUserInputForModel } from '../largeUserInput';
import { buildPromptContextSnapshot, type PromptContextSnapshot } from '../promptContextSnapshot';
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

export interface ConsumedCattySteerInjection {
  /** 消费该插嘴消息时，SDK 传入 prepareStep 的原始 messages 长度（插入位置锚点） */
  insertAtRawIndex: number;
  modelMessages: ModelMessage[];
}

/**
 * 将本轮已消费的步骤间插嘴消息按消费时的原始消息索引原位插回后续 step 的 messages 中。
 * Vercel AI SDK `prepareStep` 返回的 messages 仅覆盖当前单步请求，不会写回后续 step 的入参。
 */
export function applyConsumedSteerInjections(
  rawMessages: readonly ModelMessage[],
  injections: readonly ConsumedCattySteerInjection[],
): ModelMessage[] {
  if (injections.length === 0) {
    return [...rawMessages];
  }
  const byIndex = new Map<number, ModelMessage[]>();
  for (const injection of injections) {
    if (injection.modelMessages.length === 0) continue;
    const clampedIndex = Math.max(0, Math.min(rawMessages.length, injection.insertAtRawIndex));
    const bucket = byIndex.get(clampedIndex);
    if (bucket) {
      bucket.push(...injection.modelMessages);
    } else {
      byIndex.set(clampedIndex, [...injection.modelMessages]);
    }
  }
  const result: ModelMessage[] = [];
  for (let i = 0; i <= rawMessages.length; i += 1) {
    const injectedAtBoundary = byIndex.get(i);
    if (injectedAtBoundary) {
      result.push(...injectedAtBoundary);
    }
    if (i < rawMessages.length) {
      result.push(rawMessages[i]);
    }
  }
  return result;
}

/** 将步骤间插嘴载荷构造为符合 Catty 模型输入格式的用户消息 */
export function buildCattySteerModelMessages(
  steers: readonly (CattyStepSteerPayload & { userSkillsContext?: string })[],
  sessionId: string,
  toolOutputStore: import('../toolOutputStore').ToolOutputStore,
): ModelMessage[] {
  return steers.map((steer) => {
    const rawPrompt = steer.userSkillsContext?.trim()
      ? (steer.prompt.trim()
          ? `${steer.userSkillsContext.trim()}\n\n${steer.prompt}`
          : steer.userSkillsContext.trim())
      : steer.prompt;
    const fittedText = fitLargeUserInputForModel(rawPrompt, sessionId, toolOutputStore);
    const modelAttachments = steer.modelAttachments ?? [];
    if (!modelAttachments.length) {
      return {
        role: 'user',
        content: fittedText,
      } satisfies ModelMessage;
    }
    const parts: Array<
      | { type: 'text'; text: string }
      | { type: 'file'; data: string; mediaType: string; filename?: string }
    > = [{ type: 'text', text: fittedText }];
    for (const attachment of modelAttachments) {
      if (attachment.mediaType.startsWith('image/')) {
        parts.push({
          type: 'file',
          data: attachment.base64Data,
          mediaType: attachment.mediaType,
        });
      } else {
        parts.push({
          type: 'file',
          data: attachment.base64Data,
          mediaType: attachment.mediaType,
          filename: attachment.filename,
        });
      }
    }
    return {
      role: 'user',
      content: parts,
    } satisfies ModelMessage;
  });
}

/** 合并初始用户技能上下文与本轮步骤间插嘴新展开的技能上下文（去重保序），用于 413/签名重试恢复 */
export function mergeCattyTurnSkillsContexts(
  initialContext: string,
  extraSteerContexts: readonly string[],
): string {
  const seen = new Set<string>();
  const merged: string[] = [];
  for (const raw of [initialContext, ...extraSteerContexts]) {
    const trimmed = raw.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    merged.push(trimmed);
  }
  return merged.join('\n\n');
}

/** 为步骤间插嘴解析新选中的用户技能上下文（跳过已注入过的重复上下文）并构造模型消息 */
export async function resolveCattySteerModelMessages(
  steers: readonly CattyStepSteerPayload[],
  options: {
    sessionId: string;
    toolOutputStore: import('../toolOutputStore').ToolOutputStore;
    bridge?: ReturnType<typeof getNetcattyBridge>;
    delegated?: boolean;
    injectedSkillsContexts?: Set<string>;
    onNewSkillsContext?: (skillsContext: string) => void;
  },
): Promise<ModelMessage[]> {
  const injected = options.injectedSkillsContexts ?? new Set<string>();
  const enriched = await Promise.all(
    steers.map(async (steer) => {
      if (options.delegated) return steer;
      const hasSelectedSkills = (steer.selectedUserSkillSlugs?.length ?? 0) > 0;
      if (!hasSelectedSkills && !steer.userText.trim()) {
        return steer;
      }
      const skillsContext = (await resolveUserSkillsContext(
        options.bridge,
        steer.userText,
        steer.selectedUserSkillSlugs,
      )).trim();
      if (!skillsContext || injected.has(skillsContext)) {
        return steer;
      }
      injected.add(skillsContext);
      options.onNewSkillsContext?.(skillsContext);
      return {
        ...steer,
        userSkillsContext: skillsContext,
      };
    }),
  );
  return buildCattySteerModelMessages(enriched, options.sessionId, options.toolOutputStore);
}

export class CattyTurnDriver implements TurnDriver {
  readonly backend = 'catty' as const;

  async run(
    input: import('./types').TurnInput,
    ctx: TurnDriverContext,
  ): Promise<import('./types').TurnDriverRunResult | void> {
    if (input.backend !== 'catty') {
      throw new Error('CattyTurnDriver received non-catty input');
    }
    return await runCattyTurn(input, ctx);
  }

  abort(): void {
    // Abort is handled via AbortSignal on the turn input.
  }
}

async function runCattyTurn(
  input: CattyTurnInput,
  ctx: TurnDriverContext,
): Promise<import('./types').TurnDriverRunResult | void> {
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
  if (attachments?.length && netcattyBridge.aiMcpUpdateAttachments) {
    await netcattyBridge.aiMcpUpdateAttachments(attachments, sessionId);
  }
  const userSkillsContext = context.delegated ? '' : await resolveUserSkillsContext(
    netcattyBridge,
    trimmed,
    context.selectedUserSkillSlugs,
  );
  // 记录本轮已注入的技能上下文，防止后续插嘴重复拼接，并在 413/签名重试时保留新展开的插嘴技能
  const injectedSkillsContexts = new Set<string>();
  const extraSteerSkillsContexts: string[] = [];
  if (userSkillsContext.trim()) {
    injectedSkillsContexts.add(userSkillsContext.trim());
  }
  const modelUserText = fitLargeUserInputForModel(trimmed, sessionId, ctx.toolOutputStore);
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

  const buildTurnSystemPrompt = (skillsContext: string) => buildSystemPrompt({
    scopeType: context.scopeType,
    scopeLabel: context.scopeLabel,
    hosts: context.terminalSessions,
    permissionMode: context.globalPermissionMode,
    webSearchEnabled: isWebSearchReady(context.webSearchConfig),
    userSkillsContext: skillsContext,
    pluginContext: context.pluginContext,
  });

  const systemPrompt = buildTurnSystemPrompt(userSkillsContext);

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
    ) => buildCattySdkMessages({
      allMessages,
      contextCompaction: sessionContextCompaction,
      includeCurrentUserMessage,
      trimmed: modelUserText,
      attachments: includeCurrentUserMessage ? attachments : undefined,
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
    const toolDefinitionsForBudget = await resolveToolDefinitionsForBudget(tools);
    const computePromptBudget = (activeSystemPrompt: string) => {
      const activeFixedTokens = computeTotalInputTokens({
        messages: [],
        providerId,
        systemPrompt: activeSystemPrompt,
        toolDefinitions: toolDefinitionsForBudget,
      });
      const activeBudget = {
        contextWindow,
        maxOutputTokens: compactionMaxOutputTokens,
        providerId,
        fixedTokens: activeFixedTokens,
      };
      const { reservedTokens: activeFixedHistoryReserve } = computeHistoryBudget(activeBudget);
      return {
        fixedTokens: activeFixedTokens,
        budget: activeBudget,
        fixedHistoryReserve: activeFixedHistoryReserve,
      };
    };
    const initialPromptBudget = computePromptBudget(systemPrompt);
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

    const uiHistory = currentSession?.messages ?? [];
    // 应用重启后，先从历史恢复任务，再处理“继续”等简短输入。
    if (!ctx.sessionStateStore.get(sessionId).userGoal) {
      const historicalGoal = extractLatestUserGoal(uiHistory);
      if (historicalGoal) {
        ctx.sessionStateStore.mergeFromUserGoal(sessionId, historicalGoal);
      }
    }

    const compactMessages = async (
      messages: ModelMessage[],
      options: {
        force?: boolean;
        compressForRequestTooLargeRetry?: boolean;
        protectRecentMessages?: number;
        fixedHistoryReserve?: number;
      },
    ) => {
      const pendingHandles = ctx.toolOutputStore.listPendingHandles(sessionId);
      const sessionStateText = ctx.sessionStateStore.toReinjectionText(sessionId, { includeUserGoal: false });
      const storedUserGoal = ctx.sessionStateStore.get(sessionId).userGoal;
      const activeFixedHistoryReserve = options.fixedHistoryReserve ?? initialPromptBudget.fixedHistoryReserve;
      const result = await compactCattyMessages({
        messages,
        sessionId,
        chatSessionId: sessionId,
        provider: context.activeProvider,
        modelId: activeModelId || context.activeProvider?.defaultModel,
        reservedTokens: () => activeFixedHistoryReserve + continuationTokens(
          collectOpenAIChatAssistantFieldsForMessages(messages, openAIChatAssistantFieldsByMessage),
        ),
        maxOutputTokens: compactionMaxOutputTokens,
        model,
        toolOutputStore: ctx.toolOutputStore,
        abortSignal: signal,
        trigger: options.force ? 'force' : options.compressForRequestTooLargeRetry ? '413-retry' : 'pre-turn',
        force: options.force,
        compressForRequestTooLargeRetry: options.compressForRequestTooLargeRetry,
        maxToolResultChars: options.compressForRequestTooLargeRetry ? undefined : toolOutputMaxChars,
        protectRecentMessages: options.protectRecentMessages,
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
          if (options.compressForRequestTooLargeRetry && trace.did413Fallback) {
            console.warn('[Catty] Request content compressed after forced context compaction.');
          }
        },
        reinjection: {
          permissionMode: context.permissionMode ?? context.globalPermissionMode,
          sessionStateText,
          userGoal: storedUserGoal,
          sessionScopeSummary: pendingHandles.length
            ? `Pending tool output handles: ${pendingHandles.map(h => h.id).join(', ')}`
            : undefined,
        },
      });
      return result;
    };

    const emitContextSnapshot = (
      messages: ModelMessage[],
      metadata?: Pick<PromptContextSnapshot,
        'pending' | 'stepNumber' | 'callId' | 'reportedInputTokens' | 'estimatedInputTokens' | 'rawInputEstimate' | 'contextDeltaTokens'>,
      activeFixedTokens = initialPromptBudget.fixedTokens,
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
            reservedTokens: activeFixedTokens + continuationTokens(continuationContext.openAIChatAssistantFields),
          }),
        },
      } as import('../types').AgentEvent);
    };

    const priorCompactedCount = Math.min(
      uiHistory.length,
      Math.max(0, currentSession?.contextCompaction?.compactedMessageCount ?? 0),
    );
    if (context.forceCompaction) {
      // Persist a tool-safe UI-message boundary and summarize only that head
      // slice so the durable compact coordinate system matches buildCattySdkMessages.
      const uiMessages = uiHistory;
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
      const compacted = await compactMessages(headSdkMessages, {
        force: true,
        // Summarize the entire head; the protected tail lives in UI messages.
        protectRecentMessages: 0,
      });
      if (compacted.summary) {
        const nextCompaction = {
          summary: compacted.summary,
          compactedMessageCount,
        };
        ui.persistContextCompaction?.(sessionId, nextCompaction);
        emitContextSnapshot(prepareMessagesForStream(
          buildSdkMessages(uiMessages, false, nextCompaction),
        ));
      } else {
        // Non-durable outcome: keep the meter honest (full current context).
        emitContextSnapshot(prepareMessagesForStream(buildSdkMessages(uiMessages, false)));
      }
      return;
    }

    const sdkUiEndIndices: Array<number | undefined> = [];
    let messagesForStream = buildSdkMessages(
      uiHistory,
      true,
      currentSession?.contextCompaction,
      sdkUiEndIndices,
    );
    const preTurnCompaction = await compactMessages(messagesForStream, {});
    messagesForStream = preTurnCompaction.messages;
    if (preTurnCompaction.trace?.didLlmSummarize && preTurnCompaction.summary) {
      const compactedMessageCount = resolvePersistedAutoCompactionBoundary({
        uiMessages: uiHistory,
        sdkUiEndIndices,
        compactedSdkMessageCount: preTurnCompaction.compactedCount ?? 0,
        integrityAdjusted: preTurnCompaction.integrityAdjusted === true,
      });
      if (compactedMessageCount != null && compactedMessageCount > priorCompactedCount) {
        ui.persistContextCompaction?.(sessionId, {
          summary: preTurnCompaction.summary,
          compactedMessageCount,
        });
      }
    }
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
      userGoal: extractLatestUserGoal(messagesForStream) ?? ctx.sessionStateStore.get(sessionId).userGoal,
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

    const runStream = async (
      streamMessages: ModelMessage[],
      streamAssistantMsgId: string,
      streamSystemPrompt = systemPrompt,
      streamPromptBudget = initialPromptBudget,
    ) => {
      const { fixedTokens: streamFixedTokens, budget: streamBudget } = streamPromptBudget;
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
      // 持久保留本流各步已消费的步骤间插嘴消息，确保后续 step 依然携带完整插嘴指令与技能上下文
      const consumedSteerInjections: ConsumedCattySteerInjection[] = [];
      let latestSteerUserGoal: string | undefined;

      return await processCattyStream({
        streamSessionId: sessionId,
        model,
        providerConfig: context.activeProvider,
        systemPrompt: streamSystemPrompt,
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
        onAgentEvent: (event) => {
          ctx.emit(event);
          if (event.type !== 'step_end' || pending?.stepNumber !== event.stepNumber) return;
          const { messages, estimatedInputTokens, rawInputEstimate, continuationTokens } = pending;
          pending = undefined;
          if (event.finishReason === 'error' || signal.aborted) return;
          const { stepNumber, callId, promptTokens } = event;
          // Per-step promptTokens already includes cached input. Turn totals
          // count shared prefixes repeatedly and belong only in usage stats.
          measured = Number.isSafeInteger(promptTokens) && promptTokens > 0
            ? { messages, inputTokens: promptTokens, continuationTokens }
            : undefined;
          emitContextSnapshot(messages, {
            stepNumber, callId, estimatedInputTokens, reportedInputTokens: measured?.inputTokens,
            rawInputEstimate, contextDeltaTokens: event.contextDeltaTokens,
          }, streamFixedTokens);
        },
        prepareStep: async ({ stepNumber, messages, runtimeContext: stepRuntimeContext, flushPendingUi }) => {
          const fieldTokens = continuationTokens(continuationContext.openAIChatAssistantFields);
          const previousRequest = measured && {
            messages: measured.messages,
            inputTokens: measured.inputTokens,
            additionalTokens: Math.max(0, fieldTokens - measured.continuationTokens),
          };
          const historyBudget = computeHistoryBudget({
            ...streamBudget, previousRequest, previousContinuationTokens: measured?.continuationTokens,
          });
          const rawMessageCount = messages.length;
          let nextRuntimeContext = stepRuntimeContext;
          let nextAssistantMsgId: string | undefined;

          // 仅在已完成至少一个模型步骤后消费待插嘴消息，避免在首步前产生空白助手气泡
          if (stepNumber > 0 && !signal.aborted && context.consumePendingSteers) {
            const pendingSteers = context.consumePendingSteers();
            if (pendingSteers.length > 0) {
              flushPendingUi();
              for (const steer of pendingSteers) {
                ui.addMessageToSession(sessionId, {
                  id: steer.userMessageId,
                  role: 'user',
                  content: steer.userText,
                  ...(steer.attachments?.length ? { attachments: steer.attachments } : {}),
                  ...(steer.selectedUserSkillSlugs?.length
                    ? { selectedUserSkillSlugs: steer.selectedUserSkillSlugs }
                    : {}),
                  timestamp: Date.now(),
                });
                if (steer.userText) {
                  ctx.sessionStateStore.mergeFromUserGoal(sessionId, steer.userText);
                  latestSteerUserGoal = steer.userText;
                }
                if (steer.attachments?.length && netcattyBridge.aiMcpUpdateAttachments) {
                  await netcattyBridge.aiMcpUpdateAttachments(steer.attachments, sessionId);
                }
              }
              nextAssistantMsgId = generateId();
              ui.addMessageToSession(sessionId, {
                id: nextAssistantMsgId,
                role: 'assistant',
                content: '',
                timestamp: Date.now(),
                model: activeModelId || context.activeProvider?.defaultModel || '',
                providerId: context.activeProvider?.providerId,
              });
              const steerModelMessages = await resolveCattySteerModelMessages(pendingSteers, {
                sessionId,
                toolOutputStore: ctx.toolOutputStore,
                bridge: netcattyBridge,
                delegated: context.delegated,
                injectedSkillsContexts,
                onNewSkillsContext: (skillsContext) => {
                  extraSteerSkillsContexts.push(skillsContext);
                },
              });
              consumedSteerInjections.push({
                insertAtRawIndex: rawMessageCount,
                modelMessages: steerModelMessages,
              });
            }
          }

          if (latestSteerUserGoal && nextRuntimeContext.userGoal !== latestSteerUserGoal) {
            nextRuntimeContext = {
              ...nextRuntimeContext,
              userGoal: latestSteerUserGoal,
            };
          }

          // 先按各步原始索引原位还原全部已消费的插嘴消息，再追加本步新截屏
          const messagesWithPersistedSteers = applyConsumedSteerInjections(
            messages,
            consumedSteerInjections,
          );
          const drainedScreens = drainPendingRemoteScreenImagesIntoMessages(
            messagesWithPersistedSteers,
            toolsBundle.pendingScreenImages,
          );

          const prepared = await prepareStepContext({
            messages: drainedScreens.messages,
            stepNumber,
            sessionId,
            chatSessionId: sessionId,
            providerId: context.activeProvider?.providerId,
            modelId: activeModelId,
            contextWindow,
            reservedTokens: historyBudget.reservedTokens + fieldTokens,
            previousRequest: historyBudget.previousRequest,
            maxOutputTokens: compactionMaxOutputTokens,
            toolOutputStore: ctx.toolOutputStore,
            toolOutputMaxChars,
            runtimeContext: nextRuntimeContext,
            onEvent: (event) => ctx.emit(event),
          });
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
          const estimatedInputTokens = computeTotalInputTokens({
            messages: stepMessages,
            providerId,
            reservedTokens: streamFixedTokens + fieldTokens,
            previousRequest,
          });
          // The budget estimate can already include a receipt. Keep a consistent
          // local estimate for measuring history changes between receipts.
          const messageTokens = stepMessages === prepared.messages
            ? prepared.estimatedMessageTokens
            : estimateModelMessagesTokens(stepMessages, providerId);
          pending = {
            stepNumber, messages: stepMessages, estimatedInputTokens, continuationTokens: fieldTokens,
            rawInputEstimate: streamFixedTokens + fieldTokens + messageTokens,
          };
          emitContextSnapshot(stepMessages, { pending: true, stepNumber, estimatedInputTokens }, streamFixedTokens);
          return {
            messages: stepMessages,
            runtimeContext: prepared.runtimeContext,
            ...(nextAssistantMsgId ? { nextAssistantMsgId } : {}),
          };
        },
        ui: {
          addMessageToSession: ui.addMessageToSession,
          updateMessageById: ui.updateMessageById,
        },
      });
    };

    let finalStreamResult: import('./cattyStreamProcessor').ProcessCattyStreamResult | undefined;
    try {
      finalStreamResult = await runStream(messagesForStream, assistantMsgId);
    } catch (streamErr) {
      if (signal.aborted) {
        throw streamErr;
      }

      if (isRequestTooLargeError(streamErr)) {
        if (context.delegated) console.warn('[Plugin Agent] Context compaction requested');
        else console.warn('[Catty] Request hit HTTP 413; forcing context compaction and retrying once.', streamErr);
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
            retryBaseMessages = buildSdkMessages(latestSession.messages, false, latestSession.contextCompaction);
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
        const retrySystemPrompt = extraSteerSkillsContexts.length > 0
          ? buildTurnSystemPrompt(mergeCattyTurnSkillsContexts(userSkillsContext, extraSteerSkillsContexts))
          : systemPrompt;
        const retryPromptBudget = retrySystemPrompt === systemPrompt
          ? initialPromptBudget
          : computePromptBudget(retrySystemPrompt);
        const retryMessages = prepareMessagesForStream((await compactMessages(retryBaseMessages, {
          force: true,
          compressForRequestTooLargeRetry: true,
          fixedHistoryReserve: retryPromptBudget.fixedHistoryReserve,
        })).messages);
        finalStreamResult = await runStream(retryMessages, retryAssistantMsgId, retrySystemPrompt, retryPromptBudget);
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
            retryBaseMessages = buildSdkMessages(latestSession.messages, false, latestSession.contextCompaction);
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
        const retrySystemPrompt = extraSteerSkillsContexts.length > 0
          ? buildTurnSystemPrompt(mergeCattyTurnSkillsContexts(userSkillsContext, extraSteerSkillsContexts))
          : systemPrompt;
        const retryPromptBudget = retrySystemPrompt === systemPrompt
          ? initialPromptBudget
          : computePromptBudget(retrySystemPrompt);
        finalStreamResult = await runStream(retryMessages, retryAssistantMsgId, retrySystemPrompt, retryPromptBudget);
      } else {
        throw streamErr;
      }
    }
    return finalStreamResult?.hadTerminalError ? { hadTerminalError: true } : undefined;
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
