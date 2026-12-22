import type { ModelMessage } from 'ai';
import type { ChatMessage, AIPermissionMode } from '../types';
import { sliceHead } from '../textBoundaries';
import {
  DEFAULT_CONTEXT_WINDOW_TOKENS,
  DEFAULT_PROTECT_RECENT_MESSAGES,
  findSafeCompactionSplitIndex,
  keepRecentContextMessages,
  prepareContextCompaction,
} from '../contextCompaction';
import {
  compressMessagesForRequestTooLargeRetry,
  type CompressMessagesForRequestTooLargeRetryOptions,
} from '../requestPayloadCompression';
import {
  computeCompactionThreshold,
  computeTotalInputTokens,
  DEFAULT_MAX_OUTPUT_TOKENS,
  type MeasuredRequest,
  shouldCompactByBudget,
} from './contextBudget';
import { estimateModelMessagesTokensWithKind } from './tokenEstimator';
import { pruneStaleToolContext, SYNTHETIC_REMOTE_SCREEN_MARKER } from './staleContextPruner';
import type { PrepareStepContextInput } from './turnDrivers/types';
import type {
  AgentEventListener,
  CompactionTrace,
  ContextPrepareResult,
  ContextPrepareTrigger,
} from './types';
import { repairToolMessageIntegrity } from './toolMessageIntegrity';
import { pruneFirstModelMessage } from './compactionPruner';
import { isTrivialContinuationPrompt } from './sessionState';

export interface PrepareTurnContextInput {
  messages: ModelMessage[];
  backend: 'catty' | 'external-bridge';
  contextWindow?: number;
  reservedTokens?: number;
  maxOutputTokens?: number;
  trigger: ContextPrepareTrigger;
  protectRecentMessages?: number;
  force?: boolean;
  compressForRequestTooLargeRetry?: boolean;
  maxToolResultChars?: number;
  summarize?: (messagesToSummarize: ModelMessage[]) => Promise<string>;
  /** The current archive is created during summarization, and may already have been evicted. */
  getArchiveReference?: () => string | undefined;
  onEvent?: AgentEventListener;
  sessionId?: string;
  chatSessionId?: string;
  providerId?: string | null;
  reinjection?: PostCompactReinjection;
}

export interface PostCompactReinjection {
  permissionMode?: AIPermissionMode;
  sessionScopeSummary?: string;
  sessionStateText?: string;
  userGoal?: string;
  pendingToolHandleIds?: string[];
}

function emitCompactionEvent(
  onEvent: AgentEventListener | undefined,
  input: {
    sessionId?: string;
    chatSessionId?: string;
    backend: PrepareTurnContextInput['backend'];
  },
  trace: CompactionTrace,
): void {
  if (!onEvent || !input.sessionId) return;
  onEvent({
    id: `compaction-${Date.now()}`,
    type: 'compaction',
    sessionId: input.sessionId,
    chatSessionId: input.chatSessionId,
    backend: input.backend === 'catty' ? 'catty' : 'external-sdk',
    timestamp: Date.now(),
    trace,
  });
}

function emitCompactionStart(
  onEvent: AgentEventListener | undefined,
  input: {
    sessionId?: string;
    chatSessionId?: string;
    backend: PrepareTurnContextInput['backend'];
  },
  trigger: ContextPrepareTrigger,
): void {
  if (!onEvent || !input.sessionId) return;
  onEvent({
    id: `compaction-start-${Date.now()}`,
    type: 'compaction_start',
    sessionId: input.sessionId,
    chatSessionId: input.chatSessionId,
    backend: input.backend === 'catty' ? 'catty' : 'external-sdk',
    timestamp: Date.now(),
    trigger,
  });
}

function applyTypedMessageCompression(
  messages: ModelMessage[],
  options?: CompressMessagesForRequestTooLargeRetryOptions,
): {
  messages: ModelMessage[];
  didAdjust: boolean;
} {
  const compressed = compressMessagesForRequestTooLargeRetry(messages, options);
  return { messages: compressed.messages, didAdjust: compressed.didAdjust };
}

function buildReinjectionMessages(reinjection?: PostCompactReinjection, archiveReference?: string): ModelMessage[] {
  if (!reinjection) return [];
  const lines: string[] = ['[Netcatty session context — preserved after compaction]'];
  if (reinjection.permissionMode) {
    lines.push(`Permission mode: ${reinjection.permissionMode}`);
  }
  if (reinjection.sessionStateText) {
    lines.push(reinjection.sessionStateText);
  }
  if (reinjection.sessionScopeSummary) {
    lines.push(reinjection.sessionScopeSummary);
  }
  if (reinjection.userGoal) {
    lines.push(`Current user goal: ${reinjection.userGoal}`);
  }
  if (reinjection.pendingToolHandleIds?.length) {
    lines.push(`Unresolved tool output handles: ${reinjection.pendingToolHandleIds.join(', ')}`);
  }
  if (archiveReference) lines.push(archiveReference);
  if (lines.length <= 1) return [];
  return [{
    role: 'user',
    content: lines.join('\n'),
  }];
}

function buildCompactionTrace(input: {
  trigger: ContextPrepareTrigger;
  tokensBefore: number;
  tokensAfter: number;
  messagesBefore: number;
  messagesAfter: number;
  compressedMessageCount: number;
  retainedTailCount: number;
  summaryLength?: number;
  didTypedCompression: boolean;
  didLlmSummarize: boolean;
  did413Fallback: boolean;
  estimatorKind?: CompactionTrace['estimatorKind'];
}): CompactionTrace {
  return {
    trigger: input.trigger,
    estimatedTokensBefore: input.tokensBefore,
    estimatedTokensAfter: input.tokensAfter,
    messagesBefore: input.messagesBefore,
    messagesAfter: input.messagesAfter,
    compressedMessageCount: input.compressedMessageCount,
    retainedTailCount: input.retainedTailCount,
    summaryLength: input.summaryLength,
    didTypedCompression: input.didTypedCompression,
    didLlmSummarize: input.didLlmSummarize,
    did413Fallback: input.did413Fallback,
    estimatorKind: input.estimatorKind,
  };
}

function isContextUnderBudgetPressure(input: {
  messages: ModelMessage[];
  contextWindow: number;
  maxOutputTokens: number;
  providerId?: string | null;
  reservedTokens?: number;
  previousRequest?: MeasuredRequest;
  force?: boolean;
  trigger?: ContextPrepareTrigger;
}): boolean {
  if (input.force || input.trigger === '413-retry' || input.trigger === 'force') {
    return true;
  }
  return shouldCompactByBudget(input);
}

export async function prepareTurnContext(
  input: PrepareTurnContextInput,
): Promise<ContextPrepareResult> {
  const contextWindow = input.contextWindow ?? DEFAULT_CONTEXT_WINDOW_TOKENS;
  const protectRecent = input.protectRecentMessages ?? DEFAULT_PROTECT_RECENT_MESSAGES;
  const maxOutputTokens = input.maxOutputTokens ?? DEFAULT_MAX_OUTPUT_TOKENS;
  const messagesBeforeCount = input.messages.length;
  const integrity = repairToolMessageIntegrity(input.messages);

  const underBudgetPressure = isContextUnderBudgetPressure({
    messages: integrity.messages,
    contextWindow,
    maxOutputTokens,
    providerId: input.providerId,
    reservedTokens: input.reservedTokens,
    force: input.force,
    trigger: input.trigger,
  });
  const stale = pruneStaleToolContext(integrity.messages, {
    underBudgetPressure,
    chatSessionId: input.chatSessionId,
  });
  let working = stale.messages;
  let didAdjust = integrity.didAdjust || stale.didAdjust;

  const tokensBeforeResult = estimateModelMessagesTokensWithKind({
    messages: working,
    providerId: input.providerId,
  });
  const tokensBefore = tokensBeforeResult.tokens;
  const estimatorKind = tokensBeforeResult.estimatorKind;

  let didTypedCompression = false;
  let didLlmSummarize = false;
  let did413Fallback = false;
  let summaryLength: number | undefined;
  let compactedCount: number | undefined;
  let retainedTailCount = working.length;

  if (input.compressForRequestTooLargeRetry || input.trigger === '413-retry') {
    const typed = applyTypedMessageCompression(working);
    working = typed.messages;
    didTypedCompression = typed.didAdjust;
    did413Fallback = typed.didAdjust;
    didAdjust = didAdjust || typed.didAdjust;
  } else {
    // Routine pre-turn pass: keep the user's attachment parts. Only the explicit
    // 413 retry above may trade them for text placeholders.
    const typed = applyTypedMessageCompression(working, {
      preserveAttachments: true,
      maxToolResultChars: input.maxToolResultChars,
    });
    if (typed.didAdjust) {
      working = typed.messages;
      didTypedCompression = true;
      didAdjust = true;
    }
  }

  if (input.summarize) {
    const compacted = await prepareContextCompaction({
      messages: working,
      contextWindow,
      reservedTokens: input.reservedTokens ?? 0,
      thresholdRatio: input.force || input.trigger === 'force' ? 0 : undefined,
      maxOutputTokens,
      providerId: input.providerId,
      protectRecentMessages: protectRecent,
      summarize: input.summarize,
    });

    if (compacted.didCompact) {
      working = compacted.messages;
      didLlmSummarize = true;
      didAdjust = true;
      summaryLength = compacted.summary?.length;
      compactedCount = compacted.compactedCount;
      retainedTailCount = compacted.retainedTailCount ?? protectRecent;
    }
  }
  if (!didLlmSummarize && (input.force || input.trigger === '413-retry' || input.trigger === 'force')) {
    working = keepRecentContextMessages(working, protectRecent);
    didAdjust = true;
    retainedTailCount = working.length;
  }

  const reinjection = buildReinjectionMessages(input.reinjection);
  // Routine output cleanup does not discard the conversation or its goals.
  // Reinserting the latest goal at the front would invalidate every turn.
  if (reinjection.length > 0 && didAdjust && (underBudgetPressure || didLlmSummarize)) {
    const reinjectionTokens = estimateModelMessagesTokensWithKind({
      messages: reinjection,
      providerId: input.providerId,
    }).tokens;
    const budget = {
      contextWindow,
      reservedTokens: input.reservedTokens ?? 0,
      maxOutputTokens,
      providerId: input.providerId,
    };
    const guard = {
      ...budget,
      reservedTokens: budget.reservedTokens + reinjectionTokens,
      protectRecentMessages: didLlmSummarize ? retainedTailCount : protectRecent,
    };
    let fitted: ModelMessage[] | undefined;
    if (didLlmSummarize && shouldCompactByBudget({ ...guard, messages: working })) {
      const tailStart = Math.max(0, working.length - retainedTailCount);
      // Try the summary and acknowledgement first, then just the current
      // archive reference. Never resume halfway through a tool loop.
      const fitPrefix = (prefix: ModelMessage[]) => {
        for (let start = tailStart; start < working.length; start++) {
          if (working[start].role !== 'user') continue;
          const candidate = [...prefix, ...working.slice(start)];
          if (shouldCompactByBudget({ ...budget, messages: candidate })) continue;
          retainedTailCount = working.length - start;
          return candidate;
        }
      };
      fitted = fitPrefix([...reinjection, ...working.slice(0, tailStart)]);
      if (!fitted) {
        const reference = input.getArchiveReference?.();
        if (reference) fitted = fitPrefix(buildReinjectionMessages(input.reinjection, reference));
      }
    }
    working = fitted ?? [...reinjection, ...applyStepBudgetGuard(working, guard).messages];
  }

  const tokensAfter = estimateModelMessagesTokensWithKind({
    messages: working,
    providerId: input.providerId,
  }).tokens;

  if (didAdjust) {
    const trace = buildCompactionTrace({
      trigger: input.trigger,
      tokensBefore,
      tokensAfter,
      messagesBefore: messagesBeforeCount,
      messagesAfter: working.length,
      compressedMessageCount: compactedCount ?? 0,
      retainedTailCount,
      summaryLength,
      didTypedCompression,
      didLlmSummarize,
      did413Fallback,
      estimatorKind,
    });
    emitCompactionEvent(input.onEvent, input, trace);
    return {
      messages: working,
      didAdjust: true,
      trace,
      compactedCount,
      integrityAdjusted: integrity.didAdjust,
    };
  }

  return { messages: working, didAdjust: false };
}

export function extractLatestUserGoal(messages: ModelMessage[] | ChatMessage[]): string | undefined {
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const message = messages[i];
    if (message.role !== 'user') continue;
    let content = '';
    if (typeof message.content === 'string') {
      content = message.content.trim();
    } else if (Array.isArray(message.content)) {
      content = (message.content as unknown[])
        .filter((part): part is { type: 'text'; text: string } => (
          typeof part === 'object'
          && part !== null
          && (part as { type?: unknown }).type === 'text'
          && typeof (part as { text?: unknown }).text === 'string'
        ))
        .map((part) => part.text.trim())
        .filter(Boolean)
        .join('\n');
    }
    if (
      content
      && !content.startsWith('[Netcatty session context')
      && !content.startsWith(SYNTHETIC_REMOTE_SCREEN_MARKER)
      && !content.startsWith('[Previous conversation summary]')
      && !content.startsWith('[Tool output handles available:')
      && !isTrivialContinuationPrompt(content)
    ) {
      return sliceHead(content, 500);
    }
  }
  return undefined;
}

function applyStepBudgetGuard(
  messages: ModelMessage[],
  input: {
    contextWindow: number;
    reservedTokens: number;
    previousRequest?: MeasuredRequest;
    maxOutputTokens: number;
    providerId?: string | null;
    protectRecentMessages: number;
  },
): { messages: ModelMessage[]; didAdjust: boolean; didTypedCompression: boolean } {
  const threshold = computeCompactionThreshold({
    contextWindow: input.contextWindow,
    maxOutputTokens: input.maxOutputTokens,
  });
  const totalFor = (current: ModelMessage[]) => computeTotalInputTokens({ ...input, messages: current });
  const total = totalFor(messages);
  if (total < threshold) {
    return { messages, didAdjust: false, didTypedCompression: false };
  }

  const splitAt = findSafeCompactionSplitIndex(messages, input.protectRecentMessages);
  const compressSplitAt = splitAt > 0
    ? splitAt
    : findSafeCompactionSplitIndex(messages, 1);
  const head = messages.slice(0, compressSplitAt);
  const tail = messages.slice(compressSplitAt);
  const compressedHead = applyTypedMessageCompression(head, { preserveAttachments: splitAt === 0 });
  let next = [...compressedHead.messages, ...tail];
  let didAdjust = compressedHead.didAdjust;

  let afterTotal = totalFor(next);
  if (afterTotal >= threshold && splitAt > 0) {
    next = keepRecentContextMessages(next, input.protectRecentMessages);
    didAdjust = true;
    afterTotal = totalFor(next);
  }
  while (afterTotal >= threshold && next.length > 2) {
    const pruned = pruneFirstModelMessage(next);
    if (!pruned.length || pruned.length === next.length) break;
    next = pruned;
    didAdjust = true;
    afterTotal = totalFor(next);
  }

  return {
    messages: next,
    didAdjust: didAdjust || next.length !== messages.length,
    didTypedCompression: compressedHead.didAdjust,
  };
}

/** Step-level typed pruning — no LLM summarize (reserved for pre-turn / 413). */
export async function prepareStepContext(
  input: PrepareStepContextInput,
): Promise<ContextPrepareResult & {
  estimatedMessageTokens: number;
  runtimeContext?: import('./cattyRuntimeContext').CattyRuntimeContext;
}> {
  const contextWindow = input.contextWindow ?? DEFAULT_CONTEXT_WINDOW_TOKENS;
  const maxOutputTokens = input.maxOutputTokens ?? DEFAULT_MAX_OUTPUT_TOKENS;
  const protectRecent = input.protectRecentMessages ?? DEFAULT_PROTECT_RECENT_MESSAGES;
  const messagesBeforeCount = input.messages.length;
  const integrity = repairToolMessageIntegrity(input.messages);

  const underBudgetPressure = isContextUnderBudgetPressure({
    messages: integrity.messages,
    contextWindow,
    maxOutputTokens,
    providerId: input.providerId,
    reservedTokens: input.reservedTokens,
    previousRequest: input.previousRequest,
  });
  const stale = pruneStaleToolContext(integrity.messages, {
    underBudgetPressure,
    chatSessionId: input.chatSessionId,
  });
  let working = stale.messages;

  // Step-level typed compression runs before every model call, so it must keep
  // multimodal parts: the user's image would otherwise never reach the model.
  const maxToolResultChars = input.toolOutputMaxChars ?? input.runtimeContext?.toolOutputMaxChars;
  const typed = compressMessagesForRequestTooLargeRetry(working, {
    preserveAttachments: true,
    maxToolResultChars,
  });
  working = typed.messages;

  const budgetGuard = applyStepBudgetGuard(working, {
    contextWindow,
    reservedTokens: input.reservedTokens ?? 0,
    previousRequest: input.previousRequest,
    maxOutputTokens,
    providerId: input.providerId,
    protectRecentMessages: protectRecent,
  });
  working = budgetGuard.messages;
  const pendingHandles = input.stepNumber > 0
    ? input.toolOutputStore?.listPendingHandles(input.chatSessionId ?? input.sessionId) ?? []
    : [];
  const unannouncedHandles = () => {
    if (!pendingHandles.length) return [];
    // Bounded tool results already carry their read handles. Announce only
    // handles whose result was pruned, so normal history needs no transient
    // user message that would disappear when the next turn is rebuilt.
    const visibleContent = working.map(message => typeof message.content === 'string'
      ? message.content : JSON.stringify(message.content));
    return pendingHandles.filter(handle => !visibleContent.some(content => content.includes(handle.id)));
  };
  let didHandleNotice = false;
  if (unannouncedHandles().length > 0) {
    // Reserve the complete list: the guard may remove an older announcement.
    // New notices belong at the tail; replacing a step-numbered prefix would
    // invalidate the entire cached conversation on every model call.
    const noticeTokens = estimateModelMessagesTokensWithKind({
      messages: [{ role: 'user', content: `[Tool output handles available: ${pendingHandles.map(h => h.id).join(', ')}]` }],
      providerId: input.providerId,
    }).tokens;
    const finalGuard = applyStepBudgetGuard(working, {
      contextWindow,
      reservedTokens: (input.reservedTokens ?? 0) + noticeTokens,
      previousRequest: input.previousRequest && {
        ...input.previousRequest,
        additionalTokens: (input.previousRequest.additionalTokens ?? 0) + noticeTokens,
      },
      maxOutputTokens,
      providerId: input.providerId,
      protectRecentMessages: protectRecent,
    });
    working = finalGuard.messages;
    const handles = unannouncedHandles();
    if (handles.length > 0) {
      working = [...working, {
        role: 'user',
        content: `[Tool output handles available: ${handles.map(h => h.id).join(', ')}]`,
      }];
      didHandleNotice = true;
    }
    budgetGuard.didAdjust = budgetGuard.didAdjust || finalGuard.didAdjust;
  }
  const didBudgetAdjust = integrity.didAdjust || stale.didAdjust || typed.didAdjust || budgetGuard.didAdjust;
  const didAdjust = didBudgetAdjust || didHandleNotice;

  const before = estimateModelMessagesTokensWithKind({
    messages: input.messages,
    providerId: input.providerId,
  });
  const after = estimateModelMessagesTokensWithKind({
    messages: working,
    providerId: input.providerId,
  });

  const trace = didBudgetAdjust ? buildCompactionTrace({
    trigger: 'step',
    tokensBefore: before.tokens,
    tokensAfter: after.tokens,
    messagesBefore: messagesBeforeCount,
    messagesAfter: working.length,
    compressedMessageCount: Math.max(0, messagesBeforeCount - working.length),
    retainedTailCount: working.length,
    didTypedCompression: typed.didAdjust || budgetGuard.didTypedCompression,
    didLlmSummarize: false,
    did413Fallback: false,
    estimatorKind: before.estimatorKind,
  }) : undefined;

  if (trace && didBudgetAdjust && input.onEvent && input.sessionId) {
    emitCompactionStart(input.onEvent, {
      sessionId: input.sessionId,
      chatSessionId: input.chatSessionId,
      backend: 'catty',
    }, 'step');
    emitCompactionEvent(input.onEvent, {
      sessionId: input.sessionId,
      chatSessionId: input.chatSessionId,
      backend: 'catty',
    }, trace);
  }

  const runtimeContext = {
    ...input.runtimeContext,
    ...(trace ? { lastCompaction: trace, lastStepAdjusted: didBudgetAdjust } : {}),
    ...(didAdjust ? { lastStepAdjusted: true } : {}),
  };

  return {
    messages: working,
    estimatedMessageTokens: after.tokens,
    didAdjust,
    trace,
    runtimeContext,
  };
}
