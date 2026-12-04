/**
 * Lightweight LLM-generated titles for AI chat sessions.
 *
 * Deliberately independent of AgentRuntime / TurnDrivers / tools: this is a
 * single short generateText call reusing Catty's model factory and secure
 * transport, mirroring the existing compaction summary at
 * `harness/cattyRuntime.ts`. Any failure (no model, abort, network) falls back
 * to the deterministic first-message truncation so title generation is never
 * on the critical path of a turn.
 */
import { generateText } from 'ai';
import {
  buildFallbackTitle,
  SESSION_TITLE_MAX_CHARS,
  SESSION_TITLE_PLACEHOLDER,
} from '../../domain/aiSessionTitle';
import {
  applyResponsesApiStatelessStoreOption,
  buildCattyReasoningProviderOptions,
  estimateReasoningOutputReserve,
  type CattyReasoningProviderOptions,
} from './cattyReasoning';
import {
  initializeModelPrivacy,
  protectModel,
  type ModelPrivacy,
  type ModelPrivacyBridge,
} from './harness/modelPrivacy';
import { redactSecretsForModel, setReversibleModelPrivacy } from './harness/modelSecretRedaction';
import { createModelFromConfig } from './sdk/providers';
import type { ChatMessage, ProviderConfig } from './types';

export { buildFallbackTitle, SESSION_TITLE_MAX_CHARS, SESSION_TITLE_PLACEHOLDER };
const TITLE_INPUT_MAX_CHARS = 600;
const TITLE_INPUT_TOTAL_MAX_CHARS = 1200;
const TITLE_MAX_OUTPUT_TOKENS = 64;
const TITLE_REASONING_MIN_OUTPUT_TOKENS = 1536;
const TITLE_REASONING_BUFFER_TOKENS = 256;
const PRIVACY_TOKEN_PREFIX = '[NC_';

const TITLE_SYSTEM_PROMPT_LINES = [
  'You write a concise title for a chat session.',
  'Reply with ONLY the title: at most 50 characters, one line, no quotes, no markdown, no explanation.',
  'Prefer the user\'s concrete goal or topic over a generic opening.',
];

const LANGUAGE_LABELS: Record<string, string> = {
  'zh-cn': 'Simplified Chinese',
  'zh-hans': 'Simplified Chinese',
  'zh': 'Simplified Chinese',
  'zh-tw': 'Traditional Chinese',
  'zh-hk': 'Traditional Chinese',
  'zh-hant': 'Traditional Chinese',
  'en': 'English',
  'es': 'Spanish',
  'ru': 'Russian',
  'ja': 'Japanese',
  'ko': 'Korean',
  'fr': 'French',
  'de': 'German',
};

export function resolveTitleLanguageLabel(language?: string | null): string | null {
  const normalized = (language ?? '').trim().toLowerCase().replace(/_/g, '-');
  if (!normalized) return null;
  if (LANGUAGE_LABELS[normalized]) return LANGUAGE_LABELS[normalized];
  const base = normalized.split('-')[0];
  if (base && LANGUAGE_LABELS[base]) return LANGUAGE_LABELS[base];
  return (language ?? '').trim();
}

export function buildTitleSystemPrompt(language?: string | null): string {
  const languageLabel = resolveTitleLanguageLabel(language);
  if (!languageLabel) return TITLE_SYSTEM_PROMPT_LINES.join(' ');
  return [
    ...TITLE_SYSTEM_PROMPT_LINES,
    `Write the title in ${languageLabel}.`,
  ].join(' ');
}

// Drop control characters before folding whitespace into a single space.
function stripControlChars(text: string): string {
  // eslint-disable-next-line no-control-regex
  return text.replace(/[\u0000-\u001f\u007f]/g, ' ');
}

export interface SessionTitleSource {
  messages: ReadonlyArray<Pick<ChatMessage, 'role' | 'content' | 'attachments'>>;
}

export interface SessionTitleGenerationOptions {
  /** Resolved provider config with `defaultModel` set to the title model. */
  config: ProviderConfig | null | undefined;
  chatSessionId: string;
  signal?: AbortSignal;
  /** Test injection point; defaults to the SDK `generateText`. */
  generateTextImpl?: typeof generateText;
  /** Test injection point; defaults to `createModelFromConfig`. */
  createModelImpl?: typeof createModelFromConfig;
  /** Test injection point; defaults to `window.netcatty` privacy bridge. */
  privacyBridge?: TitlePrivacyBridge;
  /**
   * When false, return an empty string instead of the deterministic fallback
   * on failure so explicit title regeneration preserves the existing title.
   */
  fallbackOnFailure?: boolean;
  /** User's configured UI language (e.g. 'zh-CN', 'en') for the generated title. */
  language?: string | null;
  /** Optional error observer for explicit UI feedback without breaking non-throwing contract. */
  onError?: (error: unknown) => void;
}

export interface TitleGenerationRequestOptions {
  maxOutputTokens: number;
  temperature?: number;
  providerOptions?: CattyReasoningProviderOptions;
}

function isThinkingExplicitlyDisabled(
  options: CattyReasoningProviderOptions | undefined,
): boolean {
  if (!options) return false;
  if (options.openai?.reasoningEffort === 'none') return true;
  const anthropicThinking = options.anthropic?.thinking as { type?: unknown } | undefined;
  if (anthropicThinking?.type === 'disabled') return true;
  const googleThinking = options.google?.thinkingConfig as { thinkingBudget?: unknown } | undefined;
  if (googleThinking?.thinkingBudget === 0) return true;
  return false;
}

function hasActiveReasoningOptions(
  options: CattyReasoningProviderOptions | undefined,
): boolean {
  if (!options || isThinkingExplicitlyDisabled(options)) return false;
  if (typeof options.openai?.reasoningEffort === 'string') return true;
  const anthropicThinking = options.anthropic?.thinking as { type?: unknown } | undefined;
  if (anthropicThinking && anthropicThinking.type !== 'disabled') return true;
  const googleThinking = options.google?.thinkingConfig as {
    thinkingBudget?: unknown;
    thinkingLevel?: unknown;
  } | undefined;
  if (googleThinking && (googleThinking.thinkingBudget !== 0 || typeof googleThinking.thinkingLevel === 'string')) {
    return true;
  }
  return false;
}

function isLikelyAlwaysThinkingModelId(modelId: string): boolean {
  const id = modelId.trim().toLowerCase();
  if (!id) return false;
  return (
    /(^|[^a-z0-9])(o[1-4]|r1|qwq|qwen-?3)(?:[^a-z0-9]|$)/.test(id)
    || /reasoner|reasoning|thinking/.test(id)
  );
}

/**
 * Derive output-token budget and reasoning options for a one-shot title call.
 *
 * Minimizes or disables thinking wherever the provider supports it (`effort = 'off'`),
 * and gives models whose thinking remains active (e.g. `deepseek-reasoner`, `o3`,
 * `gemini-2.5-pro`, always-on thinking relays) enough completion headroom so
 * reasoning tokens do not exhaust the budget before the visible title is emitted.
 * Visible title length is still capped separately by `normalizeGeneratedTitle`.
 */
export function resolveTitleGenerationRequestOptions(
  config: Pick<ProviderConfig, 'providerId' | 'style' | 'advancedParams' | 'openaiApi' | 'defaultModel'>,
): TitleGenerationRequestOptions {
  const modelId = config.defaultModel;
  const reasoningOptions = buildCattyReasoningProviderOptions(config, 'off', modelId);
  const providerOptions = applyResponsesApiStatelessStoreOption(config, reasoningOptions, modelId);
  const explicitlyDisabled = isThinkingExplicitlyDisabled(reasoningOptions);
  const reasoningActive = hasActiveReasoningOptions(reasoningOptions)
    || (!explicitlyDisabled && !!modelId && isLikelyAlwaysThinkingModelId(modelId));

  if (!reasoningActive) {
    return {
      maxOutputTokens: TITLE_MAX_OUTPUT_TOKENS,
      temperature: 0,
      ...(providerOptions ? { providerOptions } : {}),
    };
  }

  const reserve = estimateReasoningOutputReserve(reasoningOptions);
  return {
    maxOutputTokens: Math.max(TITLE_REASONING_MIN_OUTPUT_TOKENS, reserve + TITLE_REASONING_BUFFER_TOKENS),
    ...(providerOptions ? { providerOptions } : {}),
  };
}

function truncateTitleInput(content: string, maxChars: number): string {
  if (content.length <= maxChars) return content;
  let end = maxChars;
  // Avoid splitting a UTF-16 surrogate pair.
  if (end > 0) {
    const code = content.charCodeAt(end - 1);
    if (code >= 0xd800 && code <= 0xdbff) end -= 1;
  }
  let sliced = content.slice(0, end);
  // Avoid cutting inside a reversible privacy placeholder token (`[NC_...]`),
  // since a broken prefix would trip downstream privacy validation or corrupt the token.
  const openToken = sliced.lastIndexOf(PRIVACY_TOKEN_PREFIX);
  if (openToken >= 0 && sliced.indexOf(']', openToken) < 0 && content.indexOf(']', openToken) >= end) {
    sliced = sliced.slice(0, openToken).trimEnd();
  } else {
    for (let prefixLen = PRIVACY_TOKEN_PREFIX.length - 1; prefixLen >= 1; prefixLen -= 1) {
      const start = end - prefixLen;
      if (start >= 0 && content.startsWith(PRIVACY_TOKEN_PREFIX, start) && content.indexOf(']', start) >= end) {
        sliced = sliced.slice(0, start).trimEnd();
        break;
      }
    }
  }
  return sliced ? `${sliced}...` : '...';
}

/**
 * Extract a compact, bounded prompt input: the first two user messages only.
 * Tool/assistant text is noise for a title and would waste tokens.
 */
export function buildTitlePrompt(source: SessionTitleSource): string {
  const userMessages = source.messages.filter((message) => message?.role === 'user');
  const parts: string[] = [];
  let total = 0;
  for (const message of userMessages.slice(0, 2)) {
    let content = typeof message.content === 'string' ? message.content : '';
    content = stripControlChars(content).replace(/\s+/g, ' ').trim();
    if (!content && Array.isArray(message.attachments) && message.attachments.length > 0) {
      content = message.attachments
        .map((attachment) => (attachment as { filename?: string; name?: string })?.filename
          ?? (attachment as { name?: string })?.name ?? '')
        .filter(Boolean)
        .join(', ');
    }
    if (!content) continue;
    if (content.length > TITLE_INPUT_MAX_CHARS) content = truncateTitleInput(content, TITLE_INPUT_MAX_CHARS);
    if (total + content.length > TITLE_INPUT_TOTAL_MAX_CHARS) break;
    parts.push(content);
    total += content.length;
  }
  return parts.join('\n');
}

/**
 * Redact complete, un-normalized user messages BEFORE truncation so multi-line
 * secrets (such as PEM private keys longer than `TITLE_INPUT_MAX_CHARS`) keep
 * their closing delimiters intact for the privacy detector.
 */
async function redactTitleSource(
  source: SessionTitleSource,
  privacy: ModelPrivacy,
): Promise<SessionTitleSource> {
  const selected = source.messages
    .filter((message) => message?.role === 'user')
    .slice(0, 2);
  const rawValues: string[] = [];
  const apply: Array<(redacted: string) => void> = [];
  const redactedMessages: Array<Pick<ChatMessage, 'role' | 'content' | 'attachments'>> = selected.map((message) => {
    const copy: Pick<ChatMessage, 'role' | 'content' | 'attachments'> = {
      role: 'user',
      content: typeof message.content === 'string' ? message.content : '',
    };
    if (copy.content) {
      rawValues.push(copy.content);
      apply.push((value) => { copy.content = value; });
    }
    if (Array.isArray(message.attachments) && message.attachments.length > 0) {
      copy.attachments = message.attachments.map((attachment) => {
        const rec = attachment as { filename?: string; name?: string };
        const attachmentCopy = { ...rec };
        if (typeof attachmentCopy.filename === 'string' && attachmentCopy.filename) {
          rawValues.push(attachmentCopy.filename);
          apply.push((value) => { attachmentCopy.filename = value; });
        }
        if (typeof attachmentCopy.name === 'string' && attachmentCopy.name) {
          rawValues.push(attachmentCopy.name);
          apply.push((value) => { attachmentCopy.name = value; });
        }
        return attachmentCopy as NonNullable<ChatMessage['attachments']>[number];
      });
    }
    return copy;
  });

  if (rawValues.length === 0) return { messages: redactedMessages };
  const redacted = await privacy.transform('redact', rawValues);
  if (!Array.isArray(redacted) || redacted.length !== apply.length) {
    throw new Error('AI privacy protection returned an unexpected redaction result.');
  }
  for (let i = 0; i < apply.length; i += 1) {
    if (typeof redacted[i] !== 'string') {
      throw new Error('AI privacy protection returned a non-string redaction result.');
    }
    apply[i](redacted[i]);
  }
  return { messages: redactedMessages };
}

function redactTitleSourceFallback(
  source: SessionTitleSource,
  chatSessionId: string,
): SessionTitleSource {
  const selected = source.messages
    .filter((message) => message?.role === 'user')
    .slice(0, 2);
  return {
    messages: selected.map((message) => ({
      role: 'user' as const,
      content: typeof message.content === 'string'
        ? redactSecretsForModel(message.content, chatSessionId)
        : '',
      attachments: Array.isArray(message.attachments)
        ? message.attachments.map((attachment) => {
            const rec = attachment as { filename?: string; name?: string };
            return {
              ...rec,
              ...(typeof rec.filename === 'string'
                ? { filename: redactSecretsForModel(rec.filename, chatSessionId) }
                : {}),
              ...(typeof rec.name === 'string'
                ? { name: redactSecretsForModel(rec.name, chatSessionId) }
                : {}),
            } as NonNullable<ChatMessage['attachments']>[number];
          })
        : undefined,
    })),
  };
}

/** Normalize a generated title: strip wrappers/prefix, collapse to one line, cap length. */
export function normalizeGeneratedTitle(raw: string, fallback: string): string {
  let title = stripControlChars(raw ?? '').replace(/\s+/g, ' ').trim();
  // Strip wrapping quotes/markdown both before and after an optional `Title:` prefix.
  title = title.replace(/^[`"“'*#]+|[`"”'*#]+$/g, '').trim();
  title = title.replace(/^(?:title\s*[:：]\s*)/i, '').trim();
  title = title.replace(/^[`"“'*#]+|[`"”'*#]+$/g, '').trim();
  if (!title) return fallback;
  const chars = Array.from(title);
  return chars.length > SESSION_TITLE_MAX_CHARS
    ? `${chars.slice(0, SESSION_TITLE_MAX_CHARS).join('')}...`
    : title;
}

export type TitlePrivacyBridge = ModelPrivacyBridge & {
  aiPrivacyClearSession?: (chatSessionId: string) => Promise<unknown>;
};

function getPrivacyBridge(): TitlePrivacyBridge | undefined {
  if (typeof window === 'undefined') return undefined;
  return (window as unknown as { netcatty?: TitlePrivacyBridge }).netcatty;
}

/**
 * Generate a title, never throwing. Returns `fallback` when no usable model is
 * configured or on ANY failure (abort / network / malformed response).
 */
export async function generateSessionLlmTitle(
  source: SessionTitleSource,
  options: SessionTitleGenerationOptions,
): Promise<string> {
  const rawPrompt = buildTitlePrompt(source);
  const failureResult = options.fallbackOnFailure === false ? '' : buildFallbackTitle(rawPrompt);
  const config = options.config;
  if (!config || config.enabled === false || !config.defaultModel) return failureResult;
  if (!rawPrompt) return failureResult;

  const generate = options.generateTextImpl ?? generateText;
  const createModel = options.createModelImpl ?? createModelFromConfig;
  // Clearing a privacy session retires its identity, including for later title requests.
  const titleSessionId = `title_${crypto.randomUUID()}`;
  const privacyBridge = options.privacyBridge ?? getPrivacyBridge();
  try {
    const privacy = privacyBridge
      ? await initializeModelPrivacy(privacyBridge, titleSessionId)
      : undefined;
    const promptSource = privacy?.enabled
      ? await redactTitleSource(source, privacy)
      : redactTitleSourceFallback(source, titleSessionId);
    const prompt = buildTitlePrompt(promptSource);
    if (!prompt) return failureResult;

    const requestOptions = resolveTitleGenerationRequestOptions(config);
    const model = protectModel(
      createModel(config, {
        requireBridge: true,
        chatSessionId: titleSessionId,
        requestIdPrefix: `session-title_${options.chatSessionId}_`,
        streamIdleTimeoutMs: 20_000,
      }),
      privacy,
    );
    const result = await generate({
      model,
      instructions: buildTitleSystemPrompt(options.language),
      messages: [{ role: 'user', content: prompt }],
      maxOutputTokens: requestOptions.maxOutputTokens,
      ...(requestOptions.temperature !== undefined ? { temperature: requestOptions.temperature } : {}),
      ...(requestOptions.providerOptions
        ? {
            providerOptions: requestOptions.providerOptions as Parameters<typeof generateText>[0]['providerOptions'],
          }
        : {}),
      maxRetries: 0,
      abortSignal: options.signal,
      timeout: { totalMs: 30_000, chunkMs: 20_000 },
    });
    return normalizeGeneratedTitle(result.text, failureResult);
  } catch (error) {
    console.warn('[AITitle] Session title generation failed:', error);
    options.onError?.(error);
    return failureResult;
  } finally {
    setReversibleModelPrivacy(titleSessionId, false);
    if (privacyBridge?.aiPrivacyClearSession) {
      void privacyBridge.aiPrivacyClearSession(titleSessionId).catch(() => {});
    }
  }
}
