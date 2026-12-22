import type { ModelMessage } from 'ai';
import {
  estimateModelMessagesTokensWithKind,
  estimateTextTokens,
  estimateUnknownTokens,
} from './tokenEstimator';

export const COMPACTION_PROMPT_RESERVE = 150;
export const AUTO_COMPACT_BUFFER_CAP = 15_000;
export const AUTO_COMPACT_BUFFER_RATIO = 0.8;
export const COMPACTION_SUMMARY_MAX_OUTPUT_TOKENS = 1600;
export const DEFAULT_MAX_OUTPUT_TOKENS = 4096;
const MIN_OUTPUT_RESERVE = 256;
const MAX_OUTPUT_SHARE_OF_WINDOW = 0.25;

export function resolveEffectiveMaxOutputTokens(
  contextWindow: number,
  maxOutputTokens: number = DEFAULT_MAX_OUTPUT_TOKENS,
): number {
  if (contextWindow <= 0) return maxOutputTokens;
  const cappedByWindow = Math.max(
    MIN_OUTPUT_RESERVE,
    Math.floor(contextWindow * MAX_OUTPUT_SHARE_OF_WINDOW),
  );
  return Math.min(maxOutputTokens, cappedByWindow);
}

export interface ComputeCompactionThresholdInput {
  contextWindow: number;
  maxOutputTokens?: number;
  compactionPromptTokens?: number;
}

export function computeCompactionBuffer(contextWindow: number, maxOutputTokens: number): number {
  const remaining = Math.max(0, contextWindow - maxOutputTokens);
  const ratioCompactionBuffer = Math.ceil((1 - AUTO_COMPACT_BUFFER_RATIO) * remaining);
  const safeCompactionBuffer = Math.max(maxOutputTokens, ratioCompactionBuffer);
  return Math.min(safeCompactionBuffer, AUTO_COMPACT_BUFFER_CAP);
}

/** Continue-style threshold: compact before the next turn would exceed the window. */
export function computeCompactionThreshold(input: ComputeCompactionThresholdInput): number {
  const maxOutputTokens = resolveEffectiveMaxOutputTokens(
    input.contextWindow,
    input.maxOutputTokens ?? DEFAULT_MAX_OUTPUT_TOKENS,
  );
  const compactionPromptTokens = input.compactionPromptTokens ?? COMPACTION_PROMPT_RESERVE;
  const buffer = computeCompactionBuffer(input.contextWindow, maxOutputTokens);
  const threshold = input.contextWindow - maxOutputTokens - buffer - compactionPromptTokens;
  return Math.max(1, threshold);
}

/** Valid only for the same stream, with unchanged instructions, tools and model. */
export interface MeasuredRequest {
  messages: ModelMessage[];
  inputTokens: number;
  /** New provider fields appended outside the SDK message list. */
  additionalTokens?: number;
}

/**
 * Only history can be pruned. A large tool catalog may consume the whole
 * soft threshold by itself. Keep one compaction buffer of room for
 * messages, without reducing the displayed token count.
 */
export function computeHistoryBudget(input: ComputeCompactionThresholdInput & {
  fixedTokens: number;
  providerId?: string | null;
  previousRequest?: MeasuredRequest;
  previousContinuationTokens?: number;
}) {
  const output = resolveEffectiveMaxOutputTokens(input.contextWindow, input.maxOutputTokens);
  const buffer = computeCompactionBuffer(input.contextWindow, output);
  const limit = Math.max(0, computeCompactionThreshold(input) - buffer);
  const reservedTokens = Math.min(input.fixedTokens, limit);
  const previous = input.previousRequest;
  if (!previous || input.fixedTokens <= limit || previous.inputTokens <= limit) {
    return { reservedTokens, previousRequest: previous };
  }

  // The receipt includes both fixed and variable input. Never discount
  // history or borrow more than the soft buffer from a measured request.
  const history = estimateModelMessagesTokensWithKind({
    messages: previous.messages, providerId: input.providerId,
  }).tokens + (input.previousContinuationTokens ?? 0);
  const fixed = Math.min(input.fixedTokens, previous.inputTokens - history);
  const discount = Math.min(buffer, Math.max(0, fixed - limit));
  return {
    reservedTokens,
    previousRequest: { ...previous, inputTokens: previous.inputTokens - discount },
  };
}

export interface ComputeTotalInputTokensInput {
  messages: ModelMessage[];
  providerId?: string | null;
  systemPrompt?: string;
  toolNames?: string[];
  toolDefinitions?: unknown[];
  reservedTokens?: number;
  previousRequest?: MeasuredRequest;
}

export function computeTotalInputTokens(input: ComputeTotalInputTokensInput): number {
  const previous = input.previousRequest;
  if (previous && Number.isSafeInteger(previous.inputTokens) && previous.inputTokens > 0
    && isRequestMessagePrefix(previous.messages, input.messages)) {
    const delta = estimateModelMessagesTokensWithKind({
      messages: input.messages.slice(previous.messages.length),
      providerId: input.providerId,
    });
    return previous.inputTokens + delta.tokens + (previous.additionalTokens ?? 0);
  }

  const messageTokens = estimateModelMessagesTokensWithKind(input).tokens;
  const systemTokens = input.systemPrompt
    ? estimateTextTokens(input.systemPrompt, input.providerId)
    : 0;
  const tools = input.toolDefinitions ?? input.toolNames;
  const toolTokens = tools?.length ? estimateUnknownTokens({ tools }, input.providerId) : 0;
  return messageTokens + systemTokens + toolTokens + Math.max(0, Math.ceil(input.reservedTokens ?? 0));
}

// The SDK carries prepared messages forward by reference. Catty's Anthropic
// cache breakpoints can wrap them in a new object without changing the payload.
// Fall back conservatively for rebuilt content, including binary attachments.
function isRequestMessagePrefix(prefix: ModelMessage[], messages: ModelMessage[]): boolean {
  return prefix.length > 0 && prefix.length <= messages.length && prefix.every((before, index) => {
    const after = messages[index];
    return before === after || (
      before.role === after.role
      && before.content === after.content
      && requestOptions(before) === requestOptions(after)
    );
  });
}

function requestOptions(message: ModelMessage): string {
  const { anthropic, ...options } = message.providerOptions ?? {};
  const fields = { ...anthropic };
  delete fields.cacheControl;
  delete fields.cache_control;
  return JSON.stringify({ ...options, anthropic: fields });
}

export function shouldCompactByBudget(input: ComputeTotalInputTokensInput & {
  contextWindow: number;
  maxOutputTokens?: number;
  forceThreshold?: number;
}): boolean {
  const total = computeTotalInputTokens(input);
  const threshold = input.forceThreshold ?? computeCompactionThreshold({
    contextWindow: input.contextWindow,
    maxOutputTokens: input.maxOutputTokens,
  });
  return total >= threshold;
}
