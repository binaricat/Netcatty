import type { ModelMessage } from 'ai';
import { generateText, pruneMessages } from 'ai';
import { formatUserExcerpts, retainUserExcerpts } from '../../../domain/aiTaskHistory';
import { applyResponsesApiStatelessStoreOption } from '../cattyReasoning';
import {
  authoredUserText,
  buildCompactedMessages,
  CONTEXT_COMPACTION_SYSTEM_PROMPT,
  formatCompactionCheckpoint,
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
import { redactSecretsForModel } from './modelSecretRedaction';
import type { ToolOutputHandle, ToolOutputStore } from './toolOutputStore';
import { storeCompactionArchive, storeCompactionArtifact } from './compactionArtifacts';
import { fingerprintMessages, globalTwoPassCompactionCache } from './twoPassCompaction';
import type { SessionStateStore } from './sessionState';

const SUMMARY_RETRY_DELAY_MS = 10 * 60 * 1000;
const FIRST_PASS_PROMPT = 'Create the first-pass note for this stable earlier prefix. Preserve exact decisions, paths, commands, errors, and unfinished work:\n\n';
const SUMMARY_PROMPT = 'Summarize this earlier conversation context for the next model turn:\n\n';
// End with the summarization task so a long transcript cannot leave the last
// exchange as the apparent instruction. Keep room for reasoning in the cap.
const SUMMARY_CLOSING = "\n\nEnd of transcript. Write the handoff now in the user's language. Aim for 400 tokens. "
  + 'Preserve the original task, active constraints, exact identifiers and latest changes. '
  + 'Merge repeated actions into one line. Omit superseded values, acknowledgements, and completed tool output unless needed to resume.';

function completeSummary(result: { text: string; finishReason: string }, source: ModelMessage[]): string {
  if (['length', 'content-filter', 'error'].includes(result.finishReason)) return '';
  const summary = result.text.trim();
  // Some providers return a successful stop after copying the last reply.
  // Never promote that acknowledgement to the only record of the history.
  for (let i = source.length - 1; i >= 0; i--) {
    const message = source[i];
    if (message.role !== 'assistant') continue;
    const reply = typeof message.content === 'string' ? message.content
      : message.content.filter(part => part.type === 'text').map(part => part.text).join('');
    if (!reply.trim()) continue;
    return reply.trim().replace(/\s+/g, ' ') === summary.replace(/\s+/g, ' ') ? '' : summary;
  }
  return summary;
}

export interface CompactCattyMessagesInput {
  messages: ModelMessage[];
  sessionId: string;
  chatSessionId?: string;
  provider?: Pick<ProviderConfig, 'contextWindow' | 'modelContextWindows' | 'providerId' | 'advancedParams'
    | 'style' | 'openaiApi'> & { id?: string } | null;
  modelId?: string | null;
  reservedTokens?: () => number;
  postCompactionInputLimit?: number;
  previousUserExcerpts?: string[];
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
  userExcerpts?: string[];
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

function historicalUserExcerpts(messages: ModelMessage[], previous?: string[]): string[] {
  const additions: string[] = [];
  for (const message of messages) {
    if (message.role !== 'user') continue;
    const text = authoredUserText(message) ?? extractLatestUserRequest([message]);
    if (text) additions.push(redactSecretsForModel(text));
  }
  return retainUserExcerpts(previous, additions);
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
  let userExcerpts: string[] | undefined;
  let summarySource: ModelMessage[] = [];
  // The diagnostic artifact can evict the archive from a bounded store.
  const getCurrentArchive = () => archiveHandleId && input.chatSessionId
    ? input.toolOutputStore?.get(archiveHandleId, input.chatSessionId)
    : undefined;
  const reservedTokens = input.reservedTokens?.() ?? 0;
  const trigger = input.trigger ?? (input.force ? 'force' : 'pre-turn');
  const automatic = trigger !== 'force' && (trigger !== 'pre-turn' || input.protectRecentMessages == null);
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
    tokenCount(CONTEXT_COMPACTION_SYSTEM_PROMPT) + tokenCount(prompt) + tokenCount(SUMMARY_CLOSING),
  );
  const generateSummary = async (prompt: string, history: string, source: ModelMessage[]) => {
    const result = await generateText({
      model: input.model,
      providerOptions,
      instructions: CONTEXT_COMPACTION_SYSTEM_PROMPT,
      messages: [{ role: 'user', content: prompt + history + SUMMARY_CLOSING }],
      abortSignal: input.abortSignal,
      maxOutputTokens: summaryOutputTokens,
      temperature: 0,
      timeout: buildCattyCompactionTimeout(),
    });
    return completeSummary(result, source);
  };
  const estimatedInput = computeTotalInputTokens({
    messages: input.messages,
    providerId,
    reservedTokens,
  });
  const prewarmThreshold = Math.max(1, threshold - Math.ceil(contextWindow * 0.1));
  const sessionId = input.chatSessionId ?? input.sessionId;
  const fallback = input.sessionStateStore?.get(sessionId).compactionFallback;
  if (
    !input.force
    && !(fallback && Date.now() < fallback.expiresAt)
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
        return generateSummary(FIRST_PASS_PROMPT, history, prefix);
      },
    );
  }

  const summarize = async (messagesToSummarize: ModelMessage[]) => {
    // A large pending request alone can put the turn over the threshold.
    // Replacing a tiny prefix with even an empty checkpoint would cost more.
    const priorTokens = messageTokens(messagesToSummarize);
    userExcerpts = historicalUserExcerpts(messagesToSummarize, input.previousUserExcerpts);
    if (automatic && !input.force && priorTokens <= checkpointTokens(formatUserExcerpts(userExcerpts))) return '';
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
      // A cached first pass may itself have omitted a task or correction.
      const omitted = messagesToSummarize.slice(0, messagesToSummarize.length - pruned.length + (cached?.prefixLength ?? 0));
      const excerpts = formatUserExcerpts(historicalUserExcerpts(omitted));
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
    const summary = await generateSummary(SUMMARY_PROMPT, formattedHistory, messagesToSummarize);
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
    const checkpoint = formatCompactionCheckpoint(compactionSummary, userExcerpts);
    // A verbose result must not grow the durable prefix on every turn.
    // Use the same temporary recovery and retry delay as an incomplete result.
    if (automatic && checkpointTokens(checkpoint) >= priorTokens) {
      throw new Error('The summary does not reduce history.');
    }
    return checkpoint;
  };

  const reinjection = {
    ...input.reinjection,
    userGoal: input.reinjection?.userGoal ?? extractLatestUserRequest(input.messages, input.chatSessionId),
  };
  const taskReference = (excerpts?: string[]) => {
    if (!excerpts?.length) return;
    return formatUserExcerpts(excerpts.length > 2 ? [excerpts[0], excerpts[excerpts.length - 1]] : excerpts);
  };
  const archiveReference = (archive?: ToolOutputHandle) => archive
    ? `Conversation archive${archive.sourceTruncated ? ' (bounded)' : ''}: tool_output_read handleId=${archive.id}`
    : undefined;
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
    postCompactionInputLimit: input.postCompactionInputLimit,
    maxOutputTokens,
    trigger,
    compressForRequestTooLargeRetry: input.compressForRequestTooLargeRetry,
    preserveCurrentUserImagesOnRetry: true,
    maxToolResultChars: input.maxToolResultChars,
    protectRecentMessages: input.protectRecentMessages ?? (trigger === 'force' ? undefined : 'auto'),
    getTaskReference: () => taskReference(userExcerpts),
    getArchiveReference: () => archiveReference(getCurrentArchive()),
  };
  const modelKey = JSON.stringify([input.provider?.id, providerId, input.modelId, contextWindow, maxOutputTokens]);
  const recover = (prefix: ModelMessage[], archive?: ToolOutputHandle, tail?: ModelMessage[]) => {
    const previous = previousSummary(prefix);
    const excerpts = historicalUserExcerpts(prefix, previous ? undefined : input.previousUserExcerpts);
    return prepareTurnContext({
      ...request,
      force: true,
      getArchiveReference: () => archiveReference(archive),
      getTaskReference: () => taskReference(previous
        ? retainUserExcerpts(input.previousUserExcerpts, excerpts) : excerpts),
      messages: tail ?? input.messages,
      protectRecentMessages: tail?.length ?? request.protectRecentMessages,
      reinjection: {
        ...reinjection,
        sessionScopeSummary: [
          reinjection.sessionScopeSummary,
          previous,
          formatUserExcerpts(excerpts),
          archive && buildCompactionFailureArchiveNotice(archive.id, archive.sourceTruncated),
        ].filter(Boolean).join('\n') || undefined,
      },
    });
  };
  if (fallback && (trigger === 'pre-turn' || trigger === 'force')) {
    // A failed attempt must not turn into a permanent summary. Rebuild the
    // short request with this turn's goal, permissions and live handles.
    const prefix = input.messages.slice(0, fallback.prefixLength);
    const archive = fallback.archiveHandleId ? input.toolOutputStore?.get(fallback.archiveHandleId, sessionId) : undefined;
    if (!input.force && trigger === 'pre-turn' && fallback.modelKey === modelKey
      && Date.now() < fallback.expiresAt
      && input.messages[fallback.prefixLength]?.role === 'user'
      && fingerprintMessages(prefix) === fallback.fingerprint) {
      if (estimatedInput >= threshold) {
        const tail = input.messages.slice(fallback.prefixLength);
        const recovered = await recover(prefix, archive, tail);
        // The soft trigger and the lifetime of an archive are independent of
        // the failed prefix. Only retry early if a new exchange must be removed.
        if (recovered.trace?.retainedTailCount === tail.length || recovered.messages.includes(tail[0])) {
          return { messages: recovered.messages };
        }
      }
    } else {
      input.sessionStateStore?.setCompactionFallback(sessionId, undefined);
    }
  }
  let prepared: ContextPrepareResult;
  try {
    prepared = await prepareTurnContext({
      ...request,
      force: input.force,
      reinjection,
      summarize,
    });
  } catch (err) {
    if (input.abortSignal.aborted) throw err;
    // SDK exceptions may contain the entire request, including the transcript.
    console.warn('[Harness] Context compaction failed; retaining user requests and recent messages.',
      err instanceof Error && err.name === 'TimeoutError' ? 'Request timeout' : 'Summary unavailable');
    const archive = getCurrentArchive();
    prepared = await recover(summarySource, archive);
    if (trigger === 'pre-turn' && input.sessionStateStore) {
      // Attachment fitting can clone the retained user message. Use the
      // original coordinate when tool integrity repair did not change it.
      const retained = new Set(prepared.messages);
      const prefixLength = !prepared.integrityAdjusted && prepared.trace?.retainedTailCount
        ? input.messages.length - prepared.trace.retainedTailCount
        : input.messages.findIndex(m => m.role === 'user' && retained.has(m));
      if (prefixLength > 0 && input.messages[prefixLength]?.role === 'user') {
        input.sessionStateStore.setCompactionFallback(sessionId, {
          modelKey, archiveHandleId: archive?.id, expiresAt: Date.now() + SUMMARY_RETRY_DELAY_MS,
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
    userExcerpts: trace?.didLlmSummarize ? userExcerpts : undefined,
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
