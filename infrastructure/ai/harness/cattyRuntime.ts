import type { ModelMessage } from 'ai';
import { generateText, pruneMessages } from 'ai';
import { applyResponsesApiStatelessStoreOption } from '../cattyReasoning';
import {
  buildCompactedMessages,
  CONTEXT_COMPACTION_SYSTEM_PROMPT,
  formatMessagesForCompaction,
  resolveContextWindow,
  startsWithCompactionSummary,
  isAuthoredMessage,
} from '../contextCompaction';
import { compressMessagesForRequestTooLargeRetry } from '../requestPayloadCompression';
import type { ProviderConfig } from '../types';
import {
  extractLatestUserRequest,
  prepareTurnContext,
  type PrepareTurnContextInput,
} from './contextManager';
import type { CompactionTrace, ContextPrepareResult, ContextPrepareTrigger } from './types';
import { buildCattyCompactionTimeout } from './streamTimeouts';
import {
  COMPACTION_PROMPT_RESERVE,
  COMPACTION_SUMMARY_MAX_OUTPUT_TOKENS,
  DEFAULT_MAX_OUTPUT_TOKENS,
  computeCompactionThreshold,
  computeTotalInputTokens,
  resolveEffectiveMaxOutputTokens,
} from './contextBudget';
import { pruneFirstModelMessage, pruneUntilFitsCompaction } from './compactionPruner';
import { estimateTextTokens } from './tokenEstimator';
import type { ToolOutputHandle, ToolOutputStore } from './toolOutputStore';
import { storeCompactionArchive, storeCompactionArtifact } from './compactionArtifacts';
import { fingerprintMessages, globalTwoPassCompactionCache } from './twoPassCompaction';
import type { SessionStateStore } from './sessionState';

const SUMMARY_RETRY_DELAY_MS = 10 * 60 * 1000;
const FIRST_PASS_PROMPT = 'Create the first-pass note for this stable earlier prefix. Preserve exact decisions, paths, commands, errors, and unfinished work:\n\n';
const SUMMARY_PROMPT = 'Summarize this earlier conversation context for the next model turn:\n\n';

function completeSummary(result: { text: string; finishReason: string }): string {
  return ['length', 'content-filter', 'error'].includes(result.finishReason) ? '' : result.text.trim();
}

export interface CompactCattyMessagesInput {
  messages: ModelMessage[];
  sessionId: string;
  chatSessionId?: string;
  provider?: Pick<ProviderConfig, 'contextWindow' | 'modelContextWindows' | 'providerId' | 'advancedParams'
    | 'style' | 'openaiApi'> & { id?: string } | null;
  modelId?: string | null;
  reservedTokens?: () => number;
  model: Parameters<typeof generateText>[0]['model'];
  abortSignal: AbortSignal;
  trigger?: ContextPrepareTrigger;
  force?: boolean;
  compressForRequestTooLargeRetry?: boolean;
  /** Fix the protected tail size, e.g. zero for a manually selected prefix. */
  protectRecentMessages?: number;
  maxOutputTokens?: number;
  maxToolResultChars?: number;
  onCompactionStart?: (trigger: ContextPrepareTrigger) => void;
  onCompaction?: (trace: CompactionTrace) => void;
  toolOutputStore?: ToolOutputStore;
  sessionStateStore?: SessionStateStore;
  reinjection?: {
    userGoal?: string;
    permissionMode?: import('../types').AIPermissionMode;
    sessionScopeSummary?: string;
    sessionStateText?: string;
  };
}

export interface CompactCattyMessagesResult {
  messages: ModelMessage[];
  trace?: CompactionTrace;
  summary?: string;
  compactedCount?: number;
  integrityAdjusted?: boolean;
}

export function buildCompactionFailureArchiveNotice(
  archiveHandleId: string | undefined,
  sourceTruncated: boolean,
): string | undefined {
  return archiveHandleId
    ? `Summary unavailable. Use the preserved task and recent messages. Only for a missing detail, search the ${sourceTruncated ? 'bounded' : 'exact'} archive with tool_output_read handleId=${archiveHandleId}.`
    : undefined;
}

// Preserve the initial request and the most recent change in the omitted
// history. Include short instructions verbatim without guessing their intent.
function historicalUserExcerpts(messages: ModelMessage[], chatSessionId?: string): string | undefined {
  for (const message of messages) {
    const first = extractLatestUserRequest([message], chatSessionId);
    if (!first) continue;
    const last = extractLatestUserRequest(messages, chatSessionId);
    const excerpts = last && first !== last ? [first, last] : [first];
    return `[Earlier user excerpts for reference only. Later instructions take precedence.]\n${JSON.stringify(excerpts)}`;
  }
}

export async function compactCattyMessages(
  input: CompactCattyMessagesInput,
): Promise<CompactCattyMessagesResult> {
  const contextWindow = resolveContextWindow({
    provider: input.provider,
    modelId: input.modelId,
  });
  const maxOutputTokens = input.maxOutputTokens
    ?? input.provider?.advancedParams?.maxTokens
    ?? DEFAULT_MAX_OUTPUT_TOKENS;
  const providerId = input.provider?.providerId;
  const providerOptions = applyResponsesApiStatelessStoreOption(
    input.provider, undefined, input.modelId ?? undefined,
  ) as Parameters<typeof generateText>[0]['providerOptions'];
  let archiveHandleId: string | undefined;
  let artifactHandleId: string | undefined;
  let archiveChars: number | undefined;
  let twoPassCacheHit = false;
  let twoPassPrefixMessages: number | undefined;
  let compactionSummary: string | undefined;
  let summarySource: ModelMessage[] = [];
  // The diagnostic artifact can evict the archive from a bounded store.
  const getCurrentArchive = () => archiveHandleId && input.chatSessionId
    ? input.toolOutputStore?.get(archiveHandleId, input.chatSessionId)
    : undefined;
  const reservedTokens = input.reservedTokens?.() ?? 0;
  const trigger = input.trigger ?? (input.force ? 'force' : 'pre-turn');
  const automatic = !input.force && trigger === 'pre-turn' && input.protectRecentMessages == null;
  const threshold = computeCompactionThreshold({ contextWindow, maxOutputTokens });
  const messageTokens = (messages: ModelMessage[]) => computeTotalInputTokens({ messages, providerId });
  const checkpointTokens = (summary: string) => messageTokens(buildCompactedMessages({ summary, recentMessages: [] }));
  // Both summary calls are text-only. No main request tools or reasoning
  // reserve, and small provider windows can still leave room for history.
  const summaryOutputTokens = resolveEffectiveMaxOutputTokens(contextWindow, COMPACTION_SUMMARY_MAX_OUTPUT_TOKENS);
  const inputBudget = contextWindow - summaryOutputTokens;
  const format = (messages: ModelMessage[]) => formatMessagesForCompaction(messages, input.chatSessionId);
  const previousSummary = (messages: ModelMessage[]) => {
    const summary = messages.find(message => message.role === 'user' && !isAuthoredMessage(message)
      && typeof message.content === 'string' && message.content.startsWith('[Previous conversation summary]'));
    return summary && format([summary]);
  };
  const tokenCount = (text: string) => estimateTextTokens(text, providerId);
  const historyBudget = (prompt: string) => inputBudget - Math.max(
    COMPACTION_PROMPT_RESERVE,
    tokenCount(CONTEXT_COMPACTION_SYSTEM_PROMPT) + tokenCount(prompt),
  );
  const generateSummary = async (prompt: string, history: string) => {
    const result = await generateText({
      model: input.model,
      providerOptions,
      instructions: CONTEXT_COMPACTION_SYSTEM_PROMPT,
      messages: [{ role: 'user', content: prompt + history }],
      abortSignal: input.abortSignal,
      maxOutputTokens: summaryOutputTokens,
      temperature: 0,
      timeout: buildCattyCompactionTimeout(),
    });
    return completeSummary(result);
  };
  const estimatedInput = computeTotalInputTokens({
    messages: input.messages,
    providerId,
    reservedTokens,
  });
  const prewarmThreshold = Math.max(1, threshold - Math.ceil(contextWindow * 0.1));
  if (
    !input.force
    && (input.trigger == null || input.trigger === 'pre-turn')
    && estimatedInput >= prewarmThreshold
    && estimatedInput < threshold
    && input.chatSessionId
    && input.modelId
  ) {
    globalTwoPassCompactionCache.start(
      input.chatSessionId,
      input.modelId,
      input.messages,
      async prefix => {
        if (prefix.length <= 2 && startsWithCompactionSummary(input.messages)) return '';
        if (messageTokens(prefix) <= checkpointTokens('')) return '';
        const history = format(prefix);
        if (tokenCount(history) > historyBudget(FIRST_PASS_PROMPT)) return '';
        return generateSummary(FIRST_PASS_PROMPT, history);
      },
    );
  }

  const summarize = async (messagesToSummarize: ModelMessage[]) => {
    // A large pending request alone can put the turn over the threshold.
    // Replacing a tiny prefix with even an empty checkpoint would cost more.
    const priorTokens = messageTokens(messagesToSummarize);
    if (automatic && priorTokens <= checkpointTokens('')) return '';
    summarySource = messagesToSummarize;
    const summarizeTrigger = input.compressForRequestTooLargeRetry ? '413-retry' : trigger;
    input.onCompactionStart?.(summarizeTrigger);
    const availableForHistory = historyBudget(SUMMARY_PROMPT);
    const prune = (messages: ModelMessage[]) => pruneUntilFitsCompaction({
      messages,
      availableForInput: availableForHistory,
      compactionPromptTokens: 0,
      providerId,
    });
    let pruned = prune(messagesToSummarize);
    // A single oversized exchange would otherwise leave an empty summary
    // request. Bound its reply here, keeping the unmodified archive below.
    if (pruned.length === 0) {
      pruned = prune(compressMessagesForRequestTooLargeRetry(messagesToSummarize).messages);
    }
    let cached = input.chatSessionId && input.modelId
      ? await globalTwoPassCompactionCache.consume(input.chatSessionId, input.modelId, pruned)
      : undefined;
    // XML wrappers can outweigh the messages in long runs of short turns.
    // Count the actual summary text, including any note or omitted requests.
    let formattedHistory = '';
    for (;;) {
      const omitted = messagesToSummarize.slice(0, messagesToSummarize.length - pruned.length);
      const excerpts = historicalUserExcerpts(omitted, input.chatSessionId);
      const history = cached
        ? [
            `[FIRST-PASS NOTE FOR ${cached.prefixLength} EARLIER MESSAGES]\n${cached.note}`,
            `[REMAINING EXACT MESSAGES]\n${format(pruned.slice(cached.prefixLength))}`,
          ].join('\n\n')
        : format(pruned);
      // Pruning removes the oldest pair first. The new summary must still
      // carry forward the earlier checkpoint, including its recovery handle.
      const candidate = [previousSummary(omitted), excerpts, history].filter(Boolean).join('\n\n');
      let excess = tokenCount(candidate) - availableForHistory;
      if (excess <= 0) {
        formattedHistory = candidate;
        break;
      }
      if (!pruned.length) break;
      if (cached) {
        cached = undefined;
        continue;
      }
      // Remove whole exchanges in batches, then recheck the new excerpts.
      while (excess > 0 && pruned.length) {
        const next = pruneFirstModelMessage(pruned);
        excess -= tokenCount(format(pruned.slice(0, pruned.length - next.length)));
        pruned = next;
      }
    }
    twoPassCacheHit = Boolean(cached);
    twoPassPrefixMessages = cached?.prefixLength;
    // Archive the untouched turn input. messagesToSummarize has already passed
    // through integrity repair and stale-result pruning, so it is not an exact
    // recovery source even though it is the right input for the summary model.
    const exactFormattedHistory = format(input.messages);
    archiveChars = exactFormattedHistory.length;
    if (input.toolOutputStore && input.chatSessionId) {
      const archive = storeCompactionArchive(
        input.toolOutputStore,
        input.chatSessionId,
        exactFormattedHistory,
      );
      archiveHandleId = archive.id;
    }
    if (!formattedHistory.trim()) throw new Error('No history fits the summary request.');
    const summary = await generateSummary(SUMMARY_PROMPT, formattedHistory);
    if (!summary) throw new Error('Incomplete summary.');
    if (input.toolOutputStore && input.chatSessionId) {
      artifactHandleId = storeCompactionArtifact(
        input.toolOutputStore,
        input.chatSessionId,
        {
          trigger: summarizeTrigger,
          modelId: input.modelId,
          archiveHandleId,
          formattedHistory,
          summary,
        },
      ).id;
    }
    const currentArchive = getCurrentArchive();
    const archiveNotice = currentArchive
      ? `\n\n[${currentArchive.sourceTruncated ? 'Bounded conversation snapshot (source exceeded the local archive cap)' : 'Exact conversation snapshot'} archived locally: handleId=${currentArchive.id}. Use tool_output_read search/range only when the summary lacks a needed exact detail.]`
      : '';
    compactionSummary = `${summary}${archiveNotice}`;
    // A verbose result must not grow the durable prefix on every turn.
    // Use the same temporary recovery and retry delay as an incomplete result.
    if (automatic && checkpointTokens(compactionSummary) >= priorTokens) {
      throw new Error('The summary does not reduce history.');
    }
    return compactionSummary;
  };

  const reinjection = {
    ...input.reinjection,
    userGoal: input.reinjection?.userGoal ?? extractLatestUserRequest(input.messages, input.chatSessionId),
  };
  // The fallback has the same prompt, tools and output reserve as the normal
  // request. Otherwise step zero can immediately trim away the recovered task.
  const request: PrepareTurnContextInput = {
    messages: input.messages,
    backend: 'catty',
    sessionId: input.sessionId,
    chatSessionId: input.chatSessionId,
    providerId,
    contextWindow,
    reservedTokens,
    maxOutputTokens,
    trigger,
    compressForRequestTooLargeRetry: input.compressForRequestTooLargeRetry,
    preserveCurrentUserImagesOnRetry: true,
    maxToolResultChars: input.maxToolResultChars,
    protectRecentMessages: input.protectRecentMessages ?? (trigger === 'force' ? undefined : 'auto'),
  };
  const sessionId = input.chatSessionId ?? input.sessionId;
  const modelKey = JSON.stringify([input.provider?.id, providerId, input.modelId, contextWindow, maxOutputTokens]);
  const recover = (prefix: ModelMessage[], archive?: ToolOutputHandle, tail?: ModelMessage[]) =>
    prepareTurnContext({
      ...request,
      force: true,
      messages: tail ?? input.messages,
      protectRecentMessages: tail?.length ?? request.protectRecentMessages,
      reinjection: {
        ...reinjection,
        sessionScopeSummary: [
          reinjection.sessionScopeSummary,
          previousSummary(prefix),
          historicalUserExcerpts(prefix, input.chatSessionId),
          archive && buildCompactionFailureArchiveNotice(archive.id, archive.sourceTruncated),
        ].filter(Boolean).join('\n') || undefined,
      },
    });
  const fallback = input.sessionStateStore?.get(sessionId).compactionFallback;
  if (fallback && (trigger === 'pre-turn' || trigger === 'force')) {
    // A failed attempt must not turn into a permanent summary. Rebuild the
    // short request with this turn's goal, permissions and live handles.
    const prefix = input.messages.slice(0, fallback.prefixLength);
    const archive = input.toolOutputStore?.get(fallback.archiveHandleId, sessionId);
    if (!input.force && trigger === 'pre-turn' && archive && fallback.modelKey === modelKey
      && Date.now() < fallback.expiresAt && estimatedInput >= threshold
      && input.messages[fallback.prefixLength]?.role === 'user'
      && fingerprintMessages(prefix) === fallback.fingerprint) {
      const tail = input.messages.slice(fallback.prefixLength);
      const { messages } = await recover(prefix, archive, tail);
      // A new large exchange needs a fresh summary, not another silent trim.
      if (messages.includes(tail[0]) && typeof messages[0]?.content === 'string'
        && messages[0].content.includes(archive.id)
        && computeTotalInputTokens({ messages, reservedTokens, providerId }) < threshold) {
        return { messages };
      }
    }
    input.sessionStateStore?.setCompactionFallback(sessionId, undefined);
  }
  let prepared: ContextPrepareResult;
  try {
    prepared = await prepareTurnContext({
      ...request,
      force: input.force,
      reinjection,
      summarize,
      getArchiveReference: () => {
        const archive = getCurrentArchive();
        if (!archive) return undefined;
        return `Conversation archive${archive.sourceTruncated ? ' (bounded)' : ''}: tool_output_read handleId=${archive.id}`;
      },
    });
  } catch (err) {
    if (input.abortSignal.aborted) throw err;
    // SDK exceptions may contain the entire request, including the transcript.
    console.warn('[Harness] Context compaction failed; retaining user requests and recent messages.',
      err instanceof Error && err.name === 'TimeoutError' ? 'Request timeout' : 'Summary unavailable');
    const archive = getCurrentArchive();
    prepared = await recover(summarySource, archive);
    if (trigger === 'pre-turn' && archive && input.sessionStateStore) {
      // Use the actual retained turn after tool repair and budget fitting.
      const retained = new Set(prepared.messages);
      const prefixLength = input.messages.findIndex(m => m.role === 'user' && retained.has(m));
      if (prefixLength > 0) {
        input.sessionStateStore.setCompactionFallback(sessionId, {
          modelKey, archiveHandleId: archive.id, expiresAt: Date.now() + SUMMARY_RETRY_DELAY_MS,
          prefixLength, fingerprint: fingerprintMessages(input.messages.slice(0, prefixLength)),
        });
      }
    }
  }
  const trace = prepared.trace ? {
    ...prepared.trace,
    archiveHandleId,
    artifactHandleId,
    archiveChars,
    twoPassCacheHit,
    twoPassPrefixMessages,
  } : undefined;
  if (trace) input.onCompaction?.(trace);
  return {
    messages: prepared.messages,
    trace,
    summary: trace?.didLlmSummarize ? compactionSummary : undefined,
    compactedCount: prepared.compactedCount,
    integrityAdjusted: prepared.integrityAdjusted,
  };
}

export function prepareCattyMessagesForStream(
  messages: ModelMessage[],
  options: { preserveReasoning?: boolean } = {},
): ModelMessage[] {
  const pruned = pruneMessages({
    messages,
    reasoning: options.preserveReasoning ? 'none' : 'all',
    emptyMessages: 'remove',
  });
  // pruneMessages({ emptyMessages: 'remove' }) can yield [] when every message
  // was reasoning-only (or otherwise empty after stripping). AI SDK
  // standardizePrompt then throws "Invalid prompt: messages must not be empty"
  // (#4102). Refuse to hand an emptied list downstream when we still had input.
  if (pruned.length === 0 && messages.length > 0) {
    console.warn('[Catty] prepareCattyMessagesForStream refused empty prune result (#4102)');
    return messages;
  }
  return pruned;
}
