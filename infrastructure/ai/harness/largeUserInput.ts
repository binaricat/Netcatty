import type { ToolOutputHandle, ToolOutputStore } from './toolOutputStore';
import { sliceHead, sliceTail } from '../textBoundaries';
import { estimateTextTokens } from './tokenEstimator';

const LARGE_USER_INPUT_THRESHOLD_CHARS = 25_000;
const LARGE_USER_INPUT_HEAD_CHARS = 12_000;
const LARGE_USER_INPUT_TAIL_CHARS = 4_000;
// A handle and its read instructions can cost more than a short original.
const MIN_PREVIEW_CHARS = 256;

const handlesByStore = new WeakMap<ToolOutputStore, Map<string, string>>();

function hashInput(input: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < input.length; index += 1) {
    hash ^= input.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(36);
}

function getStableHandle(
  input: string,
  chatSessionId: string,
  toolOutputStore: ToolOutputStore,
): ToolOutputHandle {
  const handles = handlesByStore.get(toolOutputStore) ?? new Map<string, string>();
  handlesByStore.set(toolOutputStore, handles);
  const key = `${chatSessionId}:${input.length}:${hashInput(input)}`;
  const existingId = handles.get(key);
  const existing = existingId && toolOutputStore.get(existingId, chatSessionId);
  if (existing) return existing;

  const handle = toolOutputStore.store({
    chatSessionId,
    capabilityId: 'user.input',
    content: input,
  });
  if (!handle.evicted) handles.set(key, handle.id);
  return handle;
}

export interface UserInputBudget {
  maxTokens: number;
  /** Keep the pending request inline if it fits with a shorter reply. */
  maxCurrentTokens?: number;
  providerId?: string;
}

function previewWithNotice(
  text: string,
  notice: string,
  head: number,
  tail: number,
  fits: (text: string) => boolean,
): string {
  const preview = [sliceHead(text, head), notice, sliceTail(text, tail)].join('\n\n');
  if (preview.length < text.length && fits(preview)) return preview;
  // A small window may still fit the question on either side of a large paste.
  const short = [sliceHead(text, MIN_PREVIEW_CHARS), notice, sliceTail(text, MIN_PREVIEW_CHARS)].join('\n\n');
  return short.length < text.length && fits(short) ? short : notice;
}

/** A long request that fit on the previous turn can still be replayed verbatim. */
export function fitLargeUserInputForModel(
  input: string,
  chatSessionId: string,
  toolOutputStore: ToolOutputStore,
  budget?: UserInputBudget | ((text: string) => boolean),
): string {
  const fits = (text: string) => {
    if (typeof budget === 'function') return budget(text);
    if (!budget) return text.length <= LARGE_USER_INPUT_THRESHOLD_CHARS;
    return estimateTextTokens(text, budget.providerId) <= budget.maxTokens;
  };
  if (input.length <= MIN_PREVIEW_CHARS || fits(input)) return input;
  // Don't evict recoverable outputs for a paste that cannot be saved in full.
  if (input.length > toolOutputStore.maxUntruncatedChars) return input;
  const handle = getStableHandle(input, chatSessionId, toolOutputStore);
  if (handle.evicted || handle.sourceTruncated) return input;
  const notice = `[... large user input moved to saved output: ${input.length} chars, handleId=${handle.id}. Use tool_output_read to check omitted instructions and constraints before acting. ...]`;
  return previewWithNotice(input, notice, LARGE_USER_INPUT_HEAD_CHARS, LARGE_USER_INPUT_TAIL_CHARS, fits);
}

/** Store only terminal data. The user's request and Vault references stay inline. */
export function fitTerminalSelectionsForModel(
  selections: string,
  chatSessionId: string,
  toolOutputStore: ToolOutputStore,
  fits: (text: string) => boolean,
): string {
  if (selections.length <= MIN_PREVIEW_CHARS || fits(selections)) return selections;
  const handle = getStableHandle(selections, chatSessionId, toolOutputStore);
  if (handle.evicted) return selections;
  const details = handle.sourceTruncated ? ' (source truncated)' : '';
  const notice = `[Terminal selections saved${details}. Use tool_output_read with handleId=${handle.id} to read or search them.]`;
  return previewWithNotice(selections, notice, MIN_PREVIEW_CHARS, MIN_PREVIEW_CHARS, fits);
}
