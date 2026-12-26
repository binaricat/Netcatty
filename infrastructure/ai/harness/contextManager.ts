import type { ModelMessage } from 'ai';
import { formatUserExcerpts, retainUserExcerpts } from '../../../domain/aiTaskHistory';
import type { ChatMessage, AIPermissionMode } from '../types';
import { sliceHead } from '../textBoundaries';
import { redactSecretsForModel } from './modelSecretRedaction';
import {
  DEFAULT_CONTEXT_WINDOW_TOKENS,
  DEFAULT_PROTECT_RECENT_MESSAGES,
  authoredUserText,
  findSafeCompactionSplitIndex,
  keepRecentContextMessages,
  isAuthoredMessage,
  prepareContextCompaction,
} from '../contextCompaction';
import {
  compressMessagesForRequestTooLargeRetry,
  type CompressMessagesForRequestTooLargeRetryOptions,
} from '../requestPayloadCompression';
import {
  COMPACTION_PROMPT_RESERVE,
  COMPACTION_SUMMARY_MAX_OUTPUT_TOKENS,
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
  TurnCompactionTrigger,
} from './types';
import { repairToolMessageIntegrity } from './toolMessageIntegrity';
import { pruneFirstModelMessage } from './compactionPruner';
import { isTrivialContinuationPrompt } from './sessionState';

export interface PrepareTurnContextInput {
  messages: ModelMessage[];
  backend: 'catty' | 'external-bridge';
  contextWindow?: number;
  reservedTokens?: number;
  /** Exclusive dispatch limit including reservedTokens, applied only after the split. */
  postCompactionInputLimit?: number;
  maxOutputTokens?: number;
  trigger: TurnCompactionTrigger;
  /** 'auto' protects the current request and fits earlier complete turns by token budget. */
  protectRecentMessages?: number | 'auto';
  force?: boolean;
  compressForRequestTooLargeRetry?: boolean;
  /** Catty keeps the current request intact even when a gateway rejects its size. */
  preserveCurrentUserImagesOnRetry?: boolean;
  maxToolResultChars?: number;
  summarize?: (messagesToSummarize: ModelMessage[]) => Promise<string>;
  /** The current archive is created during summarization, and may already have been evicted. */
  getArchiveReference?: () => string | undefined;
  /** Shortest task record when a previous checkpoint cannot fit. */
  getTaskReference?: () => string | undefined;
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

const SESSION_CONTEXT_MARKER = '[Netcatty session context — preserved after compaction]';
const SUMMARY_MARKER = '[Previous conversation summary]';
const HANDLE_NOTICE_MARKER = '[Tool output handles available:';

function isSyntheticUserText(content: string): boolean {
  return content.startsWith(SESSION_CONTEXT_MARKER)
    || content.startsWith(SUMMARY_MARKER)
    || content.startsWith(HANDLE_NOTICE_MARKER)
    || content.startsWith(SYNTHETIC_REMOTE_SCREEN_MARKER);
}

function userText(message: ModelMessage | ChatMessage | undefined): string {
  if (message?.role !== 'user') return '';
  return typeof message.content === 'string'
    ? message.content
    : message.content.filter(part => part.type === 'text').map(part => part.text.trim()).filter(Boolean).join('\n');
}

function isUserTurn(message: ModelMessage): boolean {
  return message.role === 'user' && (isAuthoredMessage(message) || !isSyntheticUserText(userText(message).trimStart()));
}

function sessionHeader(message: ModelMessage | undefined): string | undefined {
  if (!message || isAuthoredMessage(message)) return;
  const text = userText(message);
  return text.startsWith(SESSION_CONTEXT_MARKER) ? text : undefined;
}

/** Consecutive requests with no intervening reply are one pending turn. */
function latestUserTurnIndex(messages: ModelMessage[], explicitTail?: number): number {
  for (let i = messages.length - 1; i >= 0; i--) {
    if (!isUserTurn(messages[i])) continue;
    const boundary = explicitTail == null ? 0 : Math.max(0, messages.length - explicitTail);
    while (i > boundary && isUserTurn(messages[i - 1])) i--;
    return i;
  }
  return -1;
}

function automaticTailSize(
  messages: ModelMessage[],
  latest: number,
  budget: {
    contextWindow: number;
    reservedTokens?: number;
    maxOutputTokens: number;
    providerId?: string | null;
  },
): number {
  // Even a short conversation can fill the window. Conversely, one request
  // can span more than ten messages when tools are involved.
  if (latest < 0) return DEFAULT_PROTECT_RECENT_MESSAGES;
  // A previous summary and its acknowledgement are not another completed
  // turn. Rewriting just those two messages cannot advance the boundary.
  const firstTurn = messages.findIndex(isUserTurn);
  if (firstTurn === latest) return messages.length;
  const first = Math.max(firstTurn + 1, messages.length - DEFAULT_PROTECT_RECENT_MESSAGES);
  for (let start = first; start < latest; start++) {
    if (!isUserTurn(messages[start])) continue;
    if (!shouldCompactByBudget({ ...budget, messages: messages.slice(start) })) {
      return messages.length - start;
    }
  }
  return messages.length - latest;
}

/** Discard only complete older turns, never the current request or half of a tool exchange. */
function fitRecentTurns(
  messages: ModelMessage[],
  startAt: number,
  prefix: ModelMessage[],
  fits: (candidate: ModelMessage[]) => boolean,
): ModelMessage[] | undefined {
  const latest = latestUserTurnIndex(messages);
  for (let start = startAt; start <= latest; start++) {
    if (!isUserTurn(messages[start])) continue;
    const candidate = [...prefix, ...messages.slice(start)];
    if (fits(candidate)) return candidate;
  }
}

function buildReinjectionMessages(reinjection: PostCompactReinjection = {}, archiveReference?: string): ModelMessage[] {
  const lines: string[] = [SESSION_CONTEXT_MARKER];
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
    lines.push(`Task context (later instructions take precedence): ${reinjection.userGoal}`);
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
  const latest = latestUserTurnIndex(working,
    typeof input.protectRecentMessages === 'number' ? input.protectRecentMessages : undefined);
  // Manual compaction passes a preselected history slice with no live request.
  const activeCount = latest < 0 || input.protectRecentMessages === 0 ? 0 : working.length - latest;

  if (input.compressForRequestTooLargeRetry || input.trigger === '413-retry') {
    const typed = applyTypedMessageCompression(working);
    if (input.preserveCurrentUserImagesOnRetry && latest >= 0 && typed.didAdjust) {
      for (let i = latest; i < working.length; i++) {
        if (isUserTurn(working[i])) typed.messages[i] = working[i];
      }
      typed.didAdjust = typed.messages.some((message, index) => message !== working[index]);
    }
    working = typed.messages;
    didTypedCompression = typed.didAdjust;
    did413Fallback = typed.didAdjust;
    didAdjust = didAdjust || typed.didAdjust;
  } else {
    // Routine pre-turn pass: keep the user's attachment parts. Only the explicit
    // 413 retry above may trade them for text placeholders.
    const typed = applyTypedMessageCompression(working, {
      preserveAttachments: true,
      preserveAssistantText: input.backend === 'catty',
      maxToolResultChars: input.maxToolResultChars,
    });
    if (typed.didAdjust) {
      working = typed.messages;
      didTypedCompression = true;
      didAdjust = true;
    }
  }

  const budget = {
    contextWindow,
    maxOutputTokens,
    providerId: input.providerId,
    reservedTokens: input.reservedTokens ?? 0,
  };
  // The current request is kept verbatim. Repeating an excerpt can crowd out
  // actual history and turn a small edit into a different cached prefix.
  const metadata = underBudgetPressure && input.reinjection?.userGoal && latest >= 0
    && input.reinjection.userGoal === extractLatestUserRequest([working[latest]], input.chatSessionId)
    ? { ...input.reinjection, userGoal: undefined }
    : input.reinjection;
  const reinjection = buildReinjectionMessages(metadata);
  let reinjectionTokens = underBudgetPressure && reinjection.length
    ? estimateModelMessagesTokensWithKind({ messages: reinjection, providerId: input.providerId }).tokens
    : 0;
  // Reserve room for the summary and its wrapper before choosing the split.
  // Otherwise a full tail can lose a turn that the summarizer never saw.
  let protectRecent = typeof input.protectRecentMessages === 'number'
    ? input.protectRecentMessages : DEFAULT_PROTECT_RECENT_MESSAGES;
  if (underBudgetPressure && input.protectRecentMessages === 'auto') {
    // Aim below the trigger by one short exchange. This only influences
    // how much completed history to summarize, never the pending request.
    const headroom = Math.min(DEFAULT_MAX_OUTPUT_TOKENS, Math.ceil(contextWindow * 0.1));
    protectRecent = automaticTailSize(working, latest, {
      ...budget,
      reservedTokens: budget.reservedTokens + reinjectionTokens + headroom
        + COMPACTION_SUMMARY_MAX_OUTPUT_TOKENS + COMPACTION_PROMPT_RESERVE,
    });
  }
  protectRecent = Math.max(activeCount, protectRecent);
  // Rewriting a summary, its acknowledgement or a handle notice alone does
  // not advance the persisted boundary, even on a forced retry.
  if (input.summarize && underBudgetPressure && (!activeCount || working.findIndex(isUserTurn) < latest)) {
    const compacted = await prepareContextCompaction({
      ...budget,
      messages: working,
      thresholdRatio: input.force || input.trigger === 'force' ? 0 : undefined,
      protectRecentMessages: protectRecent,
      minProtectRecentMessages: activeCount || undefined,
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
  const retry = input.trigger === 'context-retry' || input.trigger === '413-retry';
  if (!didLlmSummarize && (input.force || input.trigger === '413-retry' || input.trigger === 'force')) {
    working = keepRecentContextMessages(working, protectRecent);
    didAdjust = true;
    retainedTailCount = working.length;
    // A retry may already include the header plus newer task excerpts.
    const existing = sessionHeader(working[0]);
    const incoming = userText(reinjection[0]);
    if (retry && incoming && (existing === incoming || existing?.startsWith(incoming + '\n'))) {
      reinjection.length = 0;
      reinjectionTokens = 0;
    }
  }

  // Routine output cleanup does not discard the conversation or its goals.
  // Reinserting the latest goal at the front would invalidate every turn.
  if (didAdjust && underBudgetPressure && (
    reinjection.length > 0 || (didLlmSummarize && input.getArchiveReference) || input.postCompactionInputLimit != null
  )) {
    // The soft threshold decides when to compact. Reapplying it here can
    // discard a new summary or the only archive reference even when the
    // request still fits the next model call with its output reserved.
    const inputTokenLimit = input.postCompactionInputLimit;
    const guard = {
      ...budget,
      inputTokenLimit,
      reservedTokens: budget.reservedTokens + reinjectionTokens,
      protectRecentMessages: didLlmSummarize ? retainedTailCount : protectRecent,
    };
    const fits = (messages: ModelMessage[], reservedTokens: number) => !shouldCompactByBudget({
      ...budget, messages, reservedTokens, forceThreshold: inputTokenLimit,
    });
    let fitted: ModelMessage[] | undefined;
    // A rejected stream can be rebuilt from the full tool transcript. Make
    // room for the checkpoint by dropping older exchanges, without shortening
    // the current input or the last batch to meet the softer target.
    if (retry && inputTokenLimit != null && activeCount > 0
      && working.slice(-activeCount).some(message => message.role === 'tool')
      && shouldCompactByBudget({ ...budget, messages: working, reservedTokens: guard.reservedTokens })) {
      const prefix = [...reinjection, ...working.slice(0, -activeCount)];
      const active = fitActiveToolTurn(working, working.length - activeCount,
        tail => !shouldCompactByBudget({ ...budget, messages: [...prefix, ...tail] }),
        { preserveLastBatch: true });
      const candidate = [...prefix, ...active.messages];
      if (active.messages.length < activeCount && fits(candidate, budget.reservedTokens)) {
        fitted = candidate;
        retainedTailCount -= activeCount - active.messages.length;
      }
    }
    if (!fitted && (didLlmSummarize || input.force) && !fits(working, guard.reservedTokens)) {
      const splitAt = didLlmSummarize ? working.length - retainedTailCount : 0;
      // Try the summary and acknowledgement first, then just the current
      // archive reference. Never resume halfway through a tool loop.
      const fitPrefix = (prefix: ModelMessage[]) => {
        const candidate = fitRecentTurns(working, splitAt, prefix,
          messages => fits(messages, budget.reservedTokens));
        if (candidate) retainedTailCount = candidate.length - prefix.length;
        return candidate;
      };
      fitted = fitPrefix([...reinjection, ...working.slice(0, splitAt)]);
      if (!fitted && inputTokenLimit != null && reinjection.length) {
        // A large session header must not displace a usable checkpoint.
        // On failure, the task excerpts and archive live in the scope summary.
        if (didLlmSummarize) fitted = fitPrefix(working.slice(0, splitAt));
        else if (metadata?.sessionScopeSummary && metadata.sessionStateText) {
          fitted = fitPrefix(buildReinjectionMessages({ ...metadata, sessionStateText: undefined }));
        }
      }
      if (!fitted) {
        const reference = input.getArchiveReference?.();
        // A shorter header is safe only when the next step's actual
        // dispatch budget is known. Otherwise keep the full task hint.
        const task = inputTokenLimit != null ? input.getTaskReference?.() : undefined;
        if (task) {
          fitted = fitPrefix(buildReinjectionMessages({
            permissionMode: metadata?.permissionMode, sessionScopeSummary: task,
          }, reference));
        }
        if (!fitted && reference) {
          const hints = inputTokenLimit == null ? input.reinjection : metadata;
          fitted = fitPrefix(buildReinjectionMessages(hints, reference));
          if (!fitted && inputTokenLimit != null) fitted = fitPrefix(buildReinjectionMessages({}, reference));
        }
      }
      // A long summary, archive notice or session state must not crowd out
      // the actual current request when the retained context is short.
      if (!fitted && metadata?.userGoal) {
        fitted = fitPrefix(buildReinjectionMessages({ userGoal: metadata.userGoal }));
      }
      // A near-limit request may fit only without a duplicate goal or header.
      fitted ??= fitPrefix([]);
      if (!fitted && inputTokenLimit != null && activeCount > 0) {
        // Only the step guard may shrink active tool results or reject the
        // request. Do not prepend optional context to an already full turn.
        fitted = working.slice(-activeCount);
        retainedTailCount = fitted.length;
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

function latestUserText(
  messages: ModelMessage[] | ChatMessage[],
  chatSessionId?: string,
  skip?: (content: string) => boolean,
): string | undefined {
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const message = messages[i];
    if ('cattyInputRejected' in message && message.cattyInputRejected) continue;
    const content = userText(message).trim();
    if (!content || (!isAuthoredMessage(messages[i]) && isSyntheticUserText(content)) || skip?.(content)) continue;
    return sliceHead(redactSecretsForModel(content, chatSessionId), 500);
  }
}

/** Historical excerpts include every instruction, regardless of wording. */
export function extractLatestUserRequest(messages: ModelMessage[] | ChatMessage[], chatSessionId?: string) {
  return latestUserText(messages, chatSessionId);
}

export function historicalUserExcerpts(messages: ModelMessage[], previous?: string[]): string[] {
  const additions: string[] = [];
  for (const message of messages) {
    if (message.role !== 'user') continue;
    const text = authoredUserText(message) ?? extractLatestUserRequest([message]);
    if (text) additions.push(redactSecretsForModel(text));
  }
  return retainUserExcerpts(previous, additions);
}

/** Compatibility hint for restoring a task from history. Never used to select a split. */
export function extractLatestUserGoal(messages: ModelMessage[] | ChatMessage[], chatSessionId?: string) {
  return latestUserText(messages, chatSessionId, isTrivialContinuationPrompt);
}

/** Preserve the user request and the last complete tool batch, including
 * parallel results. Only shrink that batch once older ones have been removed. */
function fitActiveToolTurn(
  messages: ModelMessage[],
  latest: number,
  fits: (candidate: ModelMessage[]) => boolean,
  options?: { preserveLastBatch?: boolean },
) {
  let end = latest + 1;
  while (end < messages.length && isUserTurn(messages[end])) end++;
  const prefix = messages.slice(latest, end);
  let exchanges = messages.slice(end);
  while (true) {
    const candidate = [...prefix, ...exchanges];
    if (fits(candidate)) return { messages: candidate, didTypedCompression: false };
    const rest = pruneFirstModelMessage(exchanges);
    if (!rest.some(message => message.role === 'tool')) {
      if (options?.preserveLastBatch) return { messages: candidate, didTypedCompression: false };
      break;
    }
    exchanges = rest;
  }

  let result = { messages: [...prefix, ...exchanges], didTypedCompression: false };
  for (let limit = 4_096; limit >= 128; limit /= 2) {
    const compressed = applyTypedMessageCompression(exchanges, {
      preserveAttachments: true,
      preserveAssistantText: true,
      toolResultHardLimit: limit,
    });
    if (!compressed.didAdjust) continue;
    result = { messages: [...prefix, ...compressed.messages], didTypedCompression: true };
    if (fits(result.messages)) break;
  }
  return result;
}

function applyStepBudgetGuard(
  messages: ModelMessage[],
  input: {
    contextWindow: number;
    reservedTokens: number;
    previousRequest?: MeasuredRequest;
    inputTokenLimit?: number;
    userGoal?: string;
    maxOutputTokens: number;
    providerId?: string | null;
    protectRecentMessages: number;
  },
): { messages: ModelMessage[]; didAdjust: boolean; didTypedCompression: boolean } {
  const threshold = input.inputTokenLimit ?? computeCompactionThreshold({
    contextWindow: input.contextWindow,
    maxOutputTokens: input.maxOutputTokens,
  });
  const totalFor = (current: ModelMessage[]) => computeTotalInputTokens({ ...input, messages: current });
  const total = totalFor(messages);
  if (total < threshold) {
    return { messages, didAdjust: false, didTypedCompression: false };
  }

  const latest = latestUserTurnIndex(messages);
  const activeCount = latest < 0 ? 0 : messages.length - latest;
  const splitAt = findSafeCompactionSplitIndex(messages, Math.max(input.protectRecentMessages, activeCount));
  const head = messages.slice(0, splitAt);
  const tail = messages.slice(splitAt);
  const compressedHead = applyTypedMessageCompression(head, { preserveAttachments: true });
  let next = [...compressedHead.messages, ...tail];
  let didAdjust = compressedHead.didAdjust;

  let afterTotal = totalFor(next);
  // A later tool result may overflow a previously compacted request. Keep
  // the summary with a shorter tail, or just the task when space is tight.
  const headerLength = sessionHeader(messages[0]) ? 1 : 0;
  const hasSummary = !isAuthoredMessage(messages[headerLength]) && userText(messages[headerLength]).startsWith(SUMMARY_MARKER)
    && messages[headerLength + 1]?.role === 'assistant';
  const prefixLength = headerLength + (hasSummary ? 2 : 0);
  if (afterTotal >= threshold && latest >= 0) {
    const start = Math.max(splitAt, prefixLength);
    const fits = (candidate: ModelMessage[]) => totalFor(candidate) < threshold;
    const prefix = messages.slice(0, prefixLength);
    const fitted = fitRecentTurns(messages, start, prefix, fits);
    if (fitted) return { messages: fitted, didAdjust: true, didTypedCompression: false };
    const hasActiveTools = messages.slice(latest + 1).some(message => message.role === 'tool');
    if (hasActiveTools && prefixLength) {
      const active = fitActiveToolTurn(messages, latest, candidate => fits([...prefix, ...candidate]));
      const combined = [...prefix, ...active.messages];
      if (fits(combined)) return { ...active, messages: combined, didAdjust: true };
    }
    if (prefixLength && input.userGoal) {
      const minimal = fitRecentTurns(messages, start, buildReinjectionMessages({ userGoal: input.userGoal }), fits);
      if (minimal) return { messages: minimal, didAdjust: true, didTypedCompression: false };
    }
    if (hasActiveTools) {
      const active = fitActiveToolTurn(messages, latest, fits);
      return { ...active, didAdjust: active.didTypedCompression || active.messages.length !== messages.length };
    }
    // Only the driver can refuse a request that still exceeds the hard limit.
    return { messages: messages.slice(latest), didAdjust: latest > 0, didTypedCompression: false };
  }
  if (afterTotal >= threshold && splitAt > 0) {
    next = next.slice(splitAt);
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

/** Check at the model-call boundary, after tool returns and before generation. */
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

  const budget = {
    contextWindow,
    maxOutputTokens,
    providerId: input.providerId,
    reservedTokens: input.reservedTokens ?? 0,
    previousRequest: input.previousRequest,
  };
  const threshold = input.inputTokenLimit ?? computeCompactionThreshold(budget);
  const overBudget = (messages: ModelMessage[]) =>
    shouldCompactByBudget({ ...budget, messages, forceThreshold: threshold });
  const underBudgetPressure = overBudget(integrity.messages);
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
    preserveAssistantText: true,
    maxToolResultChars,
  });
  working = typed.messages;

  let tightenedTools = false;
  if (input.inputTokenLimit != null && overBudget(working)) {
    const tightened = applyTypedMessageCompression(working, {
      preserveAttachments: true,
      preserveAssistantText: true,
      toolResultHardLimit: 4_096,
    });
    working = tightened.messages;
    tightenedTools = tightened.didAdjust;
  }
  const beforeGuard = working;
  const budgetGuard = applyStepBudgetGuard(working, {
    ...budget,
    inputTokenLimit: threshold,
    userGoal: input.runtimeContext?.userGoal,
    protectRecentMessages: protectRecent,
  });
  working = budgetGuard.messages;
  const pendingHandles = input.stepNumber > 0
    ? input.toolOutputStore?.listPendingHandles(input.chatSessionId ?? input.sessionId, { toolResultsOnly: true }) ?? []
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
      ...budget,
      inputTokenLimit: threshold,
      userGoal: input.runtimeContext?.userGoal,
      reservedTokens: (input.reservedTokens ?? 0) + noticeTokens,
      previousRequest: input.previousRequest && {
        ...input.previousRequest,
        additionalTokens: (input.previousRequest.additionalTokens ?? 0) + noticeTokens,
      },
      protectRecentMessages: protectRecent,
    });
    working = finalGuard.messages;
    const handles = unannouncedHandles();
    if (handles.length > 0) {
      const withNotice: ModelMessage[] = [...working, {
        role: 'user',
        content: `[Tool output handles available: ${handles.map(h => h.id).join(', ')}]`,
      }];
      if (input.inputTokenLimit == null || !overBudget(withNotice)) {
        working = withNotice;
        didHandleNotice = true;
      }
    }
    budgetGuard.didAdjust = budgetGuard.didAdjust || finalGuard.didAdjust;
  }
  // A retained checkpoint can precede newer instructions pruned from the
  // middle. Keep their excerpts in one header so the next step still recognizes
  // the checkpoint immediately after it.
  if (input.stepNumber > 0 && budgetGuard.didAdjust && working.length) {
    const retained = new Set(working);
    const dropped = beforeGuard.filter(message => isUserTurn(message) && !retained.has(message));
    const excerpts = formatUserExcerpts(historicalUserExcerpts(dropped));
    const header = sessionHeader(working[0]);
    if (excerpts && !header?.includes(excerpts)) {
      const candidate: ModelMessage[] = header
        ? [{ role: 'user', content: `${header}\n${excerpts}` }, ...working.slice(1)]
        : [...buildReinjectionMessages({ sessionScopeSummary: excerpts }), ...working];
      if (!overBudget(candidate)) working = candidate;
    }
  }
  const didBudgetAdjust = integrity.didAdjust || stale.didAdjust || typed.didAdjust || tightenedTools
    || budgetGuard.didAdjust;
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
    didTypedCompression: typed.didAdjust || tightenedTools || budgetGuard.didTypedCompression,
    didLlmSummarize: false,
    did413Fallback: false,
    estimatorKind: before.estimatorKind,
  }) : undefined;

  if (trace && input.onEvent && input.sessionId) {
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
