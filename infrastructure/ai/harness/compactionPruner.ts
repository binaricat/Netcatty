import type { ModelMessage } from 'ai';
import { findFittingMessageTailStart } from './tokenEstimator';
import { COMPACTION_PROMPT_RESERVE } from './contextBudget';

function endsWithToolCall(message: ModelMessage | undefined): boolean {
  if (!message || message.role !== 'assistant' || !Array.isArray(message.content)) return false;
  return message.content.some((part) => {
    return part && typeof part === 'object' && (part as { type?: string }).type === 'tool-call';
  });
}

function startsWithToolResult(message: ModelMessage | undefined): boolean {
  if (!message || message.role !== 'tool') return false;
  if (!Array.isArray(message.content)) return true;
  return message.content.some((part) => {
    return part && typeof part === 'object' && (part as { type?: string }).type === 'tool-result';
  });
}

export function isSafeCompactionBoundary(messages: ModelMessage[], index: number): boolean {
  return !startsWithToolResult(messages[index]) && !endsWithToolCall(messages[index - 1]);
}

function skipToolResultsForward(messages: ModelMessage[], startIndex: number): number {
  let index = startIndex;
  while (index < messages.length && startsWithToolResult(messages[index])) index += 1;
  return index;
}

function findToolResultsStart(messages: ModelMessage[]): number {
  let index = messages.length;
  while (index > 0 && startsWithToolResult(messages[index - 1])) index -= 1;
  return index;
}

/** Prune from the tail while preserving valid tool-call/tool-result pairing. */
export function pruneLastModelMessage(messages: ModelMessage[]): ModelMessage[] {
  if (messages.length === 0) return messages;
  if (messages.length === 1) return [];

  const trailingToolStart = findToolResultsStart(messages);
  if (trailingToolStart < messages.length) {
    const preceding = messages[trailingToolStart - 1];
    return preceding?.role === 'assistant' && endsWithToolCall(preceding)
      ? messages.slice(0, trailingToolStart - 1)
      : messages.slice(0, trailingToolStart);
  }

  const secondToLastIndex = messages.length - 2;
  const secondToLast = messages[secondToLastIndex];

  if (secondToLast.role === 'assistant' && endsWithToolCall(secondToLast)) {
    return messages.slice(0, -2);
  }
  if (secondToLast.role === 'user') {
    return messages.slice(0, -2);
  }
  return messages.slice(0, -1);
}

function nextGroupStart(messages: ModelMessage[], start: number): number {
  const first = messages[start];
  const second = messages[start + 1];
  if (endsWithToolCall(first)) return skipToolResultsForward(messages, start + 1);
  if (startsWithToolResult(first)) return skipToolResultsForward(messages, start);
  if (first.role === 'user' && second?.role === 'assistant') {
    return endsWithToolCall(second) ? skipToolResultsForward(messages, start + 2) : start + 2;
  }
  return start + 1;
}

export function pruneFirstModelMessage(messages: ModelMessage[]): ModelMessage[] {
  return messages.length ? messages.slice(nextGroupStart(messages, 0)) : messages;
}

export interface PruneUntilFitsCompactionInput {
  messages: ModelMessage[];
  availableForInput: number;
  providerId?: string | null;
  compactionPromptTokens?: number;
}

export function pruneUntilFitsCompaction(input: PruneUntilFitsCompactionInput): ModelMessage[] {
  const reserve = input.compactionPromptTokens ?? COMPACTION_PROMPT_RESERVE;
  const { messages, availableForInput, providerId } = input;
  const earliest = findFittingMessageTailStart(messages, availableForInput - reserve, providerId);
  if (earliest === 0) return messages;

  // 与逐轮移除保持同一分组规则，仅在确定最后位置后复制一次。
  let start = 0;
  while (start < earliest) start = nextGroupStart(messages, start);
  return messages.slice(start);
}
