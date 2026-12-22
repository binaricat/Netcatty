import type { AISession, ProviderConfig } from '../infrastructure/ai/types';

export const SESSION_TITLE_PLACEHOLDER = 'New Chat';
export const SESSION_TITLE_MAX_CHARS = 50;
export const TITLE_NAMING_PREFERENCE_MAX_LENGTH = 480;
export const DEFAULT_HISTORY_TITLE_NAMING_PROMPT = [
  'Aim for 30 characters or fewer. Name the problem or task, not just its status.',
  'Keep explicit repository, product, or technology names in their original spelling.',
  'Use Project@Environment: task only if it distinguishes the problem; omit missing fields and their separators.',
  'Include the fix or a confirmed follow-up if it adds useful detail, such as an opened PR.',
].join('\n');

export function normalizeTitleNamingPreference(value: string | null | undefined): string {
  const bounded = (value ?? '').slice(0, TITLE_NAMING_PREFERENCE_MAX_LENGTH);
  return bounded.replace(/[\uD800-\uDBFF]$/, '').trim();
}

/** Provider + model chosen for one-shot session-title generation. */
export interface TitleModelConfig {
  providerId: string;
  modelId: string;
}

export interface CattyModelResolutionInput {
  providers: readonly ProviderConfig[];
  activeProviderId: string;
  activeModelId: string;
  agentProviderMap: Readonly<Record<string, string>>;
  agentModelMap: Readonly<Record<string, string>>;
}

export interface EffectiveCattyModel {
  provider: ProviderConfig | undefined;
  modelId: string;
}

export interface TitleModelResolutionInput extends CattyModelResolutionInput {
  titleModel: TitleModelConfig | null | undefined;
}

function trimText(value: string | undefined | null): string {
  return (value ?? '').trim();
}

/** Deterministic fallback: first user message truncated to 50 chars + "...". */
export function buildFallbackTitle(text: string): string {
  const normalized = text.replace(/\s+/g, ' ').trim();
  const chars = Array.from(normalized);
  return chars.length > SESSION_TITLE_MAX_CHARS
    ? `${chars.slice(0, SESSION_TITLE_MAX_CHARS).join('')}...`
    : normalized;
}

/** Whether a session currently carries no user/LLM title and is eligible for auto-titling. */
export type UserTitleApproval = Pick<AISession, 'title'> & { userTitleUpdatedAt: number };

export function canAutoTitleSession(
  session: Pick<AISession, 'title' | 'userTitleUpdatedAt'> | null | undefined,
): boolean {
  if (!session || session.userTitleUpdatedAt !== undefined) return false;
  return !session.title || session.title === SESSION_TITLE_PLACEHOLDER;
}

/**
 * Pure atomic title update.
 *
 * - When `expectedTitle` is omitted, applies `nextTitle` only if the session
 *   still exists and is untitled (`!title || title === SESSION_TITLE_PLACEHOLDER`).
 * - When `expectedTitle` is provided, applies `nextTitle` only if the session
 *   still exists and its current title equals `expectedTitle` strictly.
 */
export function applySessionTitleIfCurrent<
  T extends Pick<AISession, 'id' | 'title' | 'updatedAt' | 'userTitleUpdatedAt'> & { titleUpdatedAt?: number },
>(
  sessions: readonly T[],
  sessionId: string,
  nextTitle: string,
  expectedTitle?: string,
  now: number = Date.now(),
  approval?: UserTitleApproval,
): { sessions: T[]; updated: boolean } {
  const index = sessions.findIndex((session) => session.id === sessionId);
  if (index === -1) return { sessions: sessions as T[], updated: false };

  const current = sessions[index];
  if (current.userTitleUpdatedAt !== undefined
    && (!approval || approval.userTitleUpdatedAt !== current.userTitleUpdatedAt || approval.title !== current.title)) {
    return { sessions: sessions as T[], updated: false };
  }
  if (expectedTitle === undefined) {
    if (!canAutoTitleSession(current)) {
      return { sessions: sessions as T[], updated: false };
    }
  } else if (current.title !== expectedTitle) {
    return { sessions: sessions as T[], updated: false };
  }

  if (current.title === nextTitle) {
    return { sessions: sessions as T[], updated: false };
  }

  const next = sessions.slice();
  next[index] = {
    ...current,
    title: nextTitle,
    titleUpdatedAt: Math.max(now, (current.titleUpdatedAt ?? 0) + 1),
    updatedAt: now,
    ...(current.userTitleUpdatedAt !== undefined
      ? { userTitleUpdatedAt: Math.max(now, current.userTitleUpdatedAt + 1) }
      : {}),
  };
  return { sessions: next, updated: true };
}

/** Resolve Catty Agent's effective provider and model ID from settings + per-agent overrides. */
export function resolveCattyEffectiveModel(
  input: CattyModelResolutionInput,
): EffectiveCattyModel {
  const activeProvider = input.providers.find((provider) => provider.id === input.activeProviderId);
  const overrideId = input.agentProviderMap['catty'];
  const overrideProvider = overrideId
    ? input.providers.find((provider) => provider.id === overrideId)
    : undefined;
  const provider = overrideProvider ?? activeProvider;
  const modelId = overrideProvider
    ? (trimText(input.agentModelMap['catty']) || trimText(overrideProvider.defaultModel))
    : (trimText(provider?.defaultModel) || trimText(input.activeModelId));
  return { provider, modelId };
}

/**
 * Resolve the effective provider config for one-shot title generation:
 * an explicit, valid `titleModel` if set, otherwise Catty's current provider/model.
 * Returns `null` if the resolved provider is missing, disabled, or lacks a model.
 */
export function resolveEffectiveTitleModelConfig(
  input: TitleModelResolutionInput,
): ProviderConfig | null {
  const explicitProviderId = trimText(input.titleModel?.providerId);
  const explicitModelId = trimText(input.titleModel?.modelId);

  if (explicitProviderId || explicitModelId) {
    if (!explicitProviderId || !explicitModelId) return null;
    const base = input.providers.find((provider) => provider.id === explicitProviderId);
    if (!base || !base.enabled) return null;
    return { ...base, id: explicitProviderId, defaultModel: explicitModelId };
  }

  const catty = resolveCattyEffectiveModel(input);
  if (!catty.provider || !catty.provider.enabled || !catty.modelId) return null;
  return { ...catty.provider, id: catty.provider.id, defaultModel: catty.modelId };
}
