import type { ModelMessage } from "ai";
import { authoredUserMessage, authoredUserText, isAuthoredMessage } from "./contextCompaction";
import { sliceHead, sliceTail } from "./textBoundaries";

const RETRY_MAX_TOOL_RESULT_CHARS = 4_000;
const RETRY_MAX_MESSAGE_TEXT_CHARS = 8_000;
const TRUNCATION_MARKER = "\n\n[... output truncated for request size ...]\n\n";
const HEAD_CHARS = 800;
const TAIL_CHARS = 4_000;
const MAX_VERBOSE_LINE_CHARS = 2_000;
// Terminal streams contain control bytes by design; these patterns remove them before model use.
// eslint-disable-next-line no-control-regex
const ANSI_ESCAPE_PATTERN = /[\u001b\u009b][[\]()#;?]*(?:(?:(?:[a-zA-Z\d]*(?:;[-a-zA-Z\d/#&.:=?%@~_]+)*)?\u0007)|(?:(?:\d{1,4}(?:[;:]\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]))/g;
const LARGE_BASE64_PATTERN = /(?:[A-Za-z0-9+/]{4}){125,}(?:==|=)?/g;

export interface CompressMessagesForRequestTooLargeRetryResult {
  messages: ModelMessage[];
  didAdjust: boolean;
}

export interface CompressMessagesForRequestTooLargeRetryOptions {
  /**
   * Keep image attachments (`image` parts and `file` parts whose media type
   * starts with `image/`) instead of replacing them with a text placeholder.
   *
   * Other file parts stay placeholders. Chat providers reject types such as
   * `text/plain`, and the model reads those through attachment tools.
   * Only the 413 retry drops images as well.
   */
  preserveAttachments?: boolean;
  /** Keep prose intact during routine preparation. Emergency retries may shorten it. */
  preserveAssistantText?: boolean;
  /**
   * Inline character limit for tool results during routine turn/step passes.
   * When omitted (e.g., HTTP 413 retries or budget-pressure head compression),
   * falls back to the tight emergency cap (`RETRY_MAX_TOOL_RESULT_CHARS`).
   */
  maxToolResultChars?: number;
  /** Exact per-result character cap for an oversized final batch, without envelope allowance. */
  toolResultHardLimit?: number;
}

/**
 * Collapse noisy terminal/build output.
 * Keeps semantics while removing repeated blank lines and long duplicate runs.
 */
export function compressVerboseText(value: string): string {
  if (!value) return value;

  let compressed = value.replace(ANSI_ESCAPE_PATTERN, "");
  compressed = compressed.replace(/\r\n/g, "\n");
  compressed = collapseCarriageReturnFrames(compressed);
  // eslint-disable-next-line no-control-regex
  compressed = compressed.replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g, "");
  compressed = compressed.replace(LARGE_BASE64_PATTERN, match => `[base64-like payload omitted: ${match.length} chars]`);
  compressed = compressed.replace(/\n{4,}/g, "\n\n\n");

  const lines = compressed.split("\n").map(shortenVerboseLine);
  const deduped: string[] = [];
  let repeatCount = 0;
  for (const line of lines) {
    const previous = deduped[deduped.length - 1];
    if (previous === line) {
      repeatCount += 1;
      if (repeatCount <= 2) deduped.push(line);
      continue;
    }
    repeatCount = 0;
    deduped.push(line);
  }

  return deduped.join("\n");
}

function collapseCarriageReturnFrames(value: string): string {
  if (!value.includes("\r")) return value;
  const output: string[] = [];
  let current = "";
  for (const char of value) {
    if (char === "\r") {
      current = "";
    } else if (char === "\n") {
      output.push(current);
      current = "";
    } else {
      current += char;
    }
  }
  output.push(current);
  return output.join("\n");
}

function shortenVerboseLine(line: string): string {
  if (line.length <= MAX_VERBOSE_LINE_CHARS) return line;
  const edge = Math.floor((MAX_VERBOSE_LINE_CHARS - 80) / 2);
  return `${sliceHead(line, edge)}[... long line shortened: ${line.length} chars ...]${sliceTail(line, edge)}`;
}

export function truncateTextWithHeadAndTail(
  value: string,
  maxChars: number,
  {
    headChars,
    tailChars,
    marker = TRUNCATION_MARKER,
  }: {
    headChars?: number;
    tailChars?: number;
    marker?: string;
  } = {},
): string {
  if (value.length <= maxChars) return value;
  if (maxChars <= marker.length + 16) {
    return sliceHead(value, maxChars);
  }

  const budget = maxChars - marker.length;
  let resolvedHeadChars: number;
  let resolvedTailChars: number;
  if (headChars === undefined && tailChars === undefined && budget > HEAD_CHARS + TAIL_CHARS) {
    resolvedHeadChars = Math.max(HEAD_CHARS, Math.floor(budget * 0.2));
    resolvedTailChars = Math.max(0, budget - resolvedHeadChars);
  } else {
    resolvedHeadChars = headChars ?? HEAD_CHARS;
    resolvedTailChars = tailChars ?? TAIL_CHARS;
  }

  const head = Math.min(resolvedHeadChars, budget);
  let tail = Math.min(resolvedTailChars, Math.max(0, budget - head));
  if (head + tail > budget) {
    tail = Math.max(0, budget - head);
  }
  if (head + tail >= value.length) {
    return sliceHead(value, maxChars);
  }
  if (head + tail <= 0) {
    return sliceHead(value, maxChars);
  }

  return `${sliceHead(value, head).trimEnd()}${marker}${sliceTail(value, tail).trimStart()}`;
}

export function compressMessagesForRequestTooLargeRetry(
  messages: ModelMessage[],
  options: CompressMessagesForRequestTooLargeRetryOptions = {},
): CompressMessagesForRequestTooLargeRetryResult {
  const preserveAttachments = options.preserveAttachments === true;
  // Live SDK tool results arrive as JSON, while persisted history replays
  // their JSON.stringify payload as text. Allow the same envelope for both
  // so results already fitted by capabilityTools keep their cache prefix.
  const configured = Math.floor(options.maxToolResultChars ?? 0);
  const toolResultLimit = options.toolResultHardLimit ?? (
    Number.isFinite(configured) && configured > 0
      ? configured + Math.max(2_048, Math.floor(configured * 0.5))
      : undefined
  );
  let didAdjust = false;
  const compressedMessages = messages.map((message) => {
    const compressed = compressModelMessageForRequestRetry(
      message,
      preserveAttachments,
      toolResultLimit,
      options.preserveAssistantText,
    );
    if (compressed !== message) didAdjust = true;
    return compressed;
  });

  return {
    messages: didAdjust ? compressedMessages : messages,
    didAdjust,
  };
}

function compressModelMessageForRequestRetry(
  message: ModelMessage,
  preserveAttachments: boolean,
  toolResultLimit?: number,
  preserveAssistantText = false,
): ModelMessage {
  const preserveText = message.role === "user" || (preserveAssistantText && message.role === "assistant");
  if (typeof message.content === "string") {
    // User text is an instruction or exact input, not terminal output. Lossy
    // cleanup can alter commands even when the request is far below its limit.
    if (preserveText) return message;
    const content = compressAndTruncateText(message.content, RETRY_MAX_MESSAGE_TEXT_CHARS);
    return content === message.content ? message : ({ ...message, content } as ModelMessage);
  }

  if (!Array.isArray(message.content)) return message;

  let didAdjust = false;
  const content = message.content.map((part) => {
    if (preserveText && part.type === "text") return part;
    const compressed = compressContentPartForRequestRetry(
      part,
      preserveAttachments,
      toolResultLimit,
    );
    if (compressed !== part) didAdjust = true;
    return compressed;
  });

  if (!didAdjust) return message;
  const updated = { ...message, content } as ModelMessage;
  return isAuthoredMessage(message) ? authoredUserMessage(updated, authoredUserText(message)) : updated;
}

function compressContentPartForRequestRetry(
  part: unknown,
  preserveAttachments: boolean,
  toolResultLimit?: number,
): unknown {
  if (!part || typeof part !== "object") return part;
  const record = part as Record<string, unknown>;
  const type = record.type;

  if (type === "text" && typeof record.text === "string") {
    const text = compressAndTruncateText(record.text, RETRY_MAX_MESSAGE_TEXT_CHARS);
    return text === record.text ? part : { ...record, text };
  }

  if (type === "tool-result") {
    const output = record.output;
    if (output && typeof output === "object") {
      const outputRecord = output as Record<string, unknown>;
      if (outputRecord.type === "content" && Array.isArray(outputRecord.value)) {
        let contentChanged = false;
        const nextValue = outputRecord.value.map((contentPart) => {
          if (!contentPart || typeof contentPart !== "object") return contentPart;
          const partRecord = contentPart as Record<string, unknown>;
          if (partRecord.type === "file") {
            const fileMediaType = typeof partRecord.mediaType === "string" ? partRecord.mediaType : "";
            const keepImage = preserveAttachments && fileMediaType.startsWith("image/");
            if (!keepImage) {
              contentChanged = true;
              const details = [
                typeof partRecord.filename === "string" ? `filename=${partRecord.filename}` : undefined,
                fileMediaType ? `mediaType=${fileMediaType}` : undefined,
              ].filter(Boolean).join(", ");
              return {
                type: "text",
                text: details
                  ? `[image omitted for request size: ${details}]`
                  : "[image omitted for request size]",
              };
            }
            return contentPart;
          }
          if (partRecord.type === "text" && typeof partRecord.text === "string") {
            const limit = toolResultLimit ?? RETRY_MAX_TOOL_RESULT_CHARS;
            if (partRecord.text.length <= limit) return contentPart;
            const nextText = toolResultLimit != null
              ? truncateTextWithHeadAndTail(partRecord.text, limit)
              : compressAndTruncateText(partRecord.text, RETRY_MAX_TOOL_RESULT_CHARS);
            if (nextText === partRecord.text) return contentPart;
            contentChanged = true;
            return { ...partRecord, text: nextText };
          }
          return contentPart;
        });
        if (contentChanged) {
          return {
            ...record,
            output: {
              ...outputRecord,
              value: nextValue,
            },
          };
        }
        return part;
      }
      const text = outputRecord.type === "text" && typeof outputRecord.value === "string"
        ? outputRecord.value
        : outputRecord.type === "json" ? JSON.stringify(outputRecord.value) : undefined;
      if (text !== undefined) {
        if (toolResultLimit != null) {
          if (text.length <= toolResultLimit) return part;
          const value = truncateTextWithHeadAndTail(text, toolResultLimit);
          if (value === text) return part;
          return {
            ...record,
            output: {
              ...outputRecord,
              type: "text",
              value,
            },
          };
        }
        // Live SDK tool results are JSON, while persisted results replay as
        // text. Apply the same reduction before their first model request.
        const value = compressAndTruncateText(text, RETRY_MAX_TOOL_RESULT_CHARS);
        if (value === text) return part;
        return {
          ...record,
          output: {
            ...outputRecord,
            type: "text",
            value,
          },
        };
      }
    }
  }

  const mediaType = typeof record.mediaType === "string" ? record.mediaType : "";
  const preserveImage = preserveAttachments && (
    type === "image" || (type === "file" && mediaType.startsWith("image/"))
  );
  if (!preserveImage) {
    if (type === "image" && typeof record.image === "string") {
      return omittedAttachmentTextPart("image", record.image, record);
    }

    if (type === "file" && typeof record.data === "string") {
      return omittedAttachmentTextPart("file", record.data, record);
    }
  }

  return part;
}

function compressAndTruncateText(value: string, maxChars: number): string {
  return truncateTextWithHeadAndTail(compressVerboseText(value), maxChars);
}

function omittedAttachmentTextPart(
  label: "image" | "file",
  payload: string,
  record: Record<string, unknown>,
): { type: "text"; text: string } {
  const details = [
    typeof record.filename === "string" ? `filename=${record.filename}` : undefined,
    typeof record.mediaType === "string" ? `mediaType=${record.mediaType}` : undefined,
    `${payload.length} chars`,
  ].filter(Boolean).join(", ");

  return {
    type: "text",
    text: `[${label} attachment omitted to keep the AI request small: ${details}]`,
  };
}
