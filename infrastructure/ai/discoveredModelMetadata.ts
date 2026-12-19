import { sanitizeContextWindow } from '../../domain/aiContextWindow';

export interface DiscoveredModel {
  id: string;
  name?: string;
  contextWindow?: number;
  maxContextWindow?: number;
}

function readMaxContextWindow(model: Record<string, unknown>): number | undefined {
  return sanitizeContextWindow(model.max_context_window) ?? sanitizeContextWindow(model.maxContextWindow);
}

/**
 * Read a context window from one entry of a provider `/models` payload.
 *
 * Vendors disagree on where the window lives: OpenAI-compatible lists that
 * carry it at all usually flatten it (`context_length`, `context_window`, ...),
 * while OpenCode Go nests it under `limit.context` alongside `limit.output`.
 * Keep both shapes working so discovery can show real limits for either.
 */
export function readDiscoveredModelContextWindow(
  model: Record<string, unknown>,
): number | undefined {
  const limit = model.limit && typeof model.limit === 'object'
    ? model.limit as Record<string, unknown>
    : undefined;
  // Some gateways leave earlier aliases empty or zero. Keep looking for a
  // valid context size. Output limits such as max_tokens are unrelated.
  for (const value of [
    model.context_length, model.context_window, model.contextWindow, model.context,
    model.max_context_tokens, limit?.context,
  ]) {
    const tokens = sanitizeContextWindow(value);
    if (tokens != null) return tokens;
  }
  // Anthropic defines max_input_tokens as the model's context window.
  // Other APIs can use it for a separate, smaller input-only limit.
  const anthropicWindow = model.type === 'model' && typeof model.id === 'string' && model.id.startsWith('claude-')
    ? sanitizeContextWindow(model.max_input_tokens)
    : undefined;
  return anthropicWindow ?? readMaxContextWindow(model);
}

export function parseFetchedModels(parsed: unknown): DiscoveredModel[] {
  if (!parsed || typeof parsed !== 'object') return [];
  const { data, models } = parsed as Record<string, unknown>;
  const entries = Array.isArray(data) ? data : Array.isArray(models) ? models : [];
  const result: DiscoveredModel[] = [];
  for (const entry of entries) {
    if (!entry || typeof entry !== 'object') continue;
    const model = entry as Record<string, unknown>;
    const id = (typeof model.id === 'string' && model.id.trim())
      || (typeof model.slug === 'string' && model.slug.trim());
    if (!id) continue;
    const name = model.name ?? (model.slug ? model.display_name : undefined);
    const contextWindow = readDiscoveredModelContextWindow(model);
    const maxContextWindow = readMaxContextWindow(model);
    result.push({
      id,
      ...(typeof name === 'string' && name ? { name } : {}),
      ...(contextWindow != null ? { contextWindow } : {}),
      ...(maxContextWindow != null ? { maxContextWindow } : {}),
    });
  }
  return result;
}

function readStringArrayModalities(value: unknown): boolean | undefined {
  if (!Array.isArray(value) || value.length === 0) return undefined;
  const lower = value
    .filter((entry): entry is string => typeof entry === 'string' && entry.trim().length > 0)
    .map((entry) => entry.trim().toLowerCase());
  if (lower.length === 0) return undefined;
  return lower.some((entry) => entry === 'image' || entry === 'vision' || entry === 'multimodal');
}

/**
 * Read image/vision input support from one entry of a provider `/models`
 * payload when the vendor publishes modality or capability metadata.
 *
 * Returns `undefined` when the entry does not declare vision support so
 * callers can fall back to deterministic family heuristics without falsely
 * rejecting custom relays.
 */
export function readDiscoveredModelVisionSupport(
  model: Record<string, unknown>,
): boolean | undefined {
  if (typeof model.supports_vision === 'boolean') return model.supports_vision;
  if (typeof model.supportsVision === 'boolean') return model.supportsVision;
  if (typeof model.vision === 'boolean') return model.vision;

  const directInputModalities = readStringArrayModalities(
    model.input_modalities ?? model.inputModalities,
  );
  if (directInputModalities !== undefined) return directInputModalities;

  const architecture = model.architecture && typeof model.architecture === 'object'
    ? model.architecture as Record<string, unknown>
    : undefined;
  if (architecture) {
    const archInput = readStringArrayModalities(
      architecture.input_modalities ?? architecture.inputModalities,
    );
    if (archInput !== undefined) return archInput;
    if (typeof architecture.modality === 'string' && architecture.modality.trim()) {
      const inputSide = architecture.modality.toLowerCase().split('->')[0] ?? '';
      if (inputSide.includes('image') || inputSide.includes('vision')) return true;
      if (inputSide.includes('text')) return false;
    }
  }

  const modalities = model.modalities && typeof model.modalities === 'object'
    ? model.modalities as Record<string, unknown>
    : undefined;
  if (modalities) {
    const modInput = readStringArrayModalities(modalities.input);
    if (modInput !== undefined) return modInput;
  }

  const capabilities = model.capabilities;
  if (Array.isArray(capabilities)) {
    const lower = capabilities
      .filter((entry): entry is string => typeof entry === 'string')
      .map((entry) => entry.trim().toLowerCase());
    if (lower.includes('vision') || lower.includes('image')) return true;
  } else if (capabilities && typeof capabilities === 'object') {
    const capRecord = capabilities as Record<string, unknown>;
    if (typeof capRecord.vision === 'boolean') return capRecord.vision;
    if (typeof capRecord.image === 'boolean') return capRecord.image;
    if (typeof capRecord.image_input === 'boolean') return capRecord.image_input;
  }

  return undefined;
}
