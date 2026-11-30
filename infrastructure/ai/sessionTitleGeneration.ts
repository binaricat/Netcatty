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
import { initializeModelPrivacy, protectModel, type ModelPrivacyBridge } from './harness/modelPrivacy';
import { setReversibleModelPrivacy } from './harness/modelSecretRedaction';
import { createModelFromConfig } from './sdk/providers';
import type { ChatMessage, ProviderConfig } from './types';

export { buildFallbackTitle, SESSION_TITLE_MAX_CHARS, SESSION_TITLE_PLACEHOLDER };
const TITLE_INPUT_MAX_CHARS = 600;
const TITLE_INPUT_TOTAL_MAX_CHARS = 1200;

const TITLE_SYSTEM_PROMPT = [
  'You write a concise title for a chat session.',
  'Reply with ONLY the title: at most 50 characters, one line, no quotes, no markdown, no explanation.',
  'Prefer the user\'s concrete goal or topic over a generic opening.',
].join(' ');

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
    if (content.length > TITLE_INPUT_MAX_CHARS) content = `${content.slice(0, TITLE_INPUT_MAX_CHARS)}...`;
    if (total + content.length > TITLE_INPUT_TOTAL_MAX_CHARS) break;
    parts.push(content);
    total += content.length;
  }
  return parts.join('\n');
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

type TitlePrivacyBridge = ModelPrivacyBridge & {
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
  const prompt = buildTitlePrompt(source);
  const fallback = buildFallbackTitle(prompt);
  const config = options.config;
  if (!config || config.enabled === false || !config.defaultModel) return fallback;
  if (!prompt) return fallback;

  const generate = options.generateTextImpl ?? generateText;
  const titleSessionId = `title_${options.chatSessionId}`;
  const privacyBridge = getPrivacyBridge();
  try {
    const privacy = privacyBridge
      ? await initializeModelPrivacy(privacyBridge, titleSessionId)
      : undefined;
    const model = protectModel(
      createModelFromConfig(config, {
        requireBridge: true,
        chatSessionId: titleSessionId,
        requestIdPrefix: `session-title_${options.chatSessionId}_`,
        streamIdleTimeoutMs: 15_000,
      }),
      privacy,
    );
    const result = await generate({
      model,
      instructions: TITLE_SYSTEM_PROMPT,
      messages: [{ role: 'user', content: prompt }],
      maxOutputTokens: 40,
      temperature: 0,
      maxRetries: 0,
      abortSignal: options.signal,
      timeout: { totalMs: 20_000, chunkMs: 15_000 },
    });
    return normalizeGeneratedTitle(result.text, fallback);
  } catch {
    return fallback;
  } finally {
    setReversibleModelPrivacy(titleSessionId, false);
    if (privacyBridge?.aiPrivacyClearSession) {
      void privacyBridge.aiPrivacyClearSession(titleSessionId).catch(() => {});
    }
  }
}
