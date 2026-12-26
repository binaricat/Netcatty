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
const MIN_CONTEXT_SAFETY_MARGIN = 256;
const MAX_CONTEXT_SAFETY_MARGIN = 2_048;
const CONTEXT_SAFETY_MARGIN_RATIO = 0.01;

/** A local or provider context limit, separate from a gateway HTTP error. */
export class CattyContextBudgetError extends Error {
  constructor(readonly cattyHadToolProgress: boolean, cause?: unknown) {
    super(cause
      ? 'The model rejected the context length. Shorten the input or choose a larger model window.'
      : 'There is too little room for a reply. Split the input, reduce attachments or choose a larger model window.',
    { cause });
  }
}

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

/** Upper limit for the estimated prompt and completion together. */
export function computeContextHardWatermark(contextWindow: number): number {
  if (!Number.isSafeInteger(contextWindow) || contextWindow <= 0) return Number.POSITIVE_INFINITY;
  const margin = Math.min(MAX_CONTEXT_SAFETY_MARGIN, Math.max(
    MIN_CONTEXT_SAFETY_MARGIN,
    Math.ceil(contextWindow * CONTEXT_SAFETY_MARGIN_RATIO),
  ));
  return Math.max(1, contextWindow - margin);
}

/** Leave room for the reply between tool calls, without discounting actual usage. */
export function computeStepBudget(input: ComputeCompactionThresholdInput & {
  fixedTokens: number;
  additiveReasoningTokens: number;
}) {
  const hard = computeContextHardWatermark(input.contextWindow);
  const output = resolveEffectiveMaxOutputTokens(input.contextWindow, input.maxOutputTokens);
  const buffer = computeCompactionBuffer(input.contextWindow, output);
  const available = hard - input.additiveReasoningTokens;
  // Some small windows are smaller than the local estimate for the tool
  // catalog alone. Allow a short request to establish real usage in that case.
  const reservedTokens = input.fixedTokens >= hard
    ? Math.max(0, available - output - buffer)
    : input.fixedTokens;
  const inputTokenLimit = Math.max(1, Math.min(available,
    Math.max(available - output, reservedTokens + buffer)));
  return { reservedTokens, inputTokenLimit };
}

/**
 * The caller supplies the full input estimate for the request about to be sent,
 * including cached input. Only reserve reasoning separately if the provider
 * adds it on top of the SDK's output cap.
 */
export function resolveRequestOutputBudget(input: {
  contextWindow: number;
  inputTokens: number;
  configuredMaxOutputTokens?: number;
  reasoningReserveTokens?: number;
}): { maxOutputTokens?: number; availableOutputTokens: number } {
  const configured = input.configuredMaxOutputTokens;
  const hardWatermark = computeContextHardWatermark(input.contextWindow);
  const reasoning = input.reasoningReserveTokens ?? 0;
  const availableOutputTokens = !Number.isFinite(hardWatermark) ? Number.POSITIVE_INFINITY
    : !Number.isFinite(input.inputTokens) ? 0
      : Math.max(0, hardWatermark
        - Math.ceil(Math.max(0, input.inputTokens))
        - (Number.isFinite(reasoning) ? Math.ceil(Math.max(0, reasoning)) : 0));
  // No configuration means no new wire parameter. A zero budget must be
  // handled before dispatch and cannot be represented as a provider cap.
  const maxOutputTokens = configured != null && Number.isFinite(configured) && configured >= 1
    && availableOutputTokens > 0
    ? Math.min(Math.floor(configured), availableOutputTokens)
    : undefined;
  return { maxOutputTokens, availableOutputTokens };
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
  const threshold = computeCompactionThreshold(input);
  const limit = Math.max(0, threshold - buffer);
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
