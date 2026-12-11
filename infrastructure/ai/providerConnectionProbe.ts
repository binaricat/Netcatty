import type { AIProviderId, OpenAIApiFormat, ProviderStyle } from "./types";
import { PROVIDER_PRESETS, resolveProviderModelProtocol } from "./types";
import { normalizeAnthropicSdkBaseURL } from "./anthropicCompatBaseUrl";
import {
  buildModelDiscoveryHeaders,
  STYLE_DEFAULT_MODELS_ENDPOINT,
} from "./modelDiscoveryHeaders";
import { normalizeOllamaSdkBaseURL } from "./ollamaCompatBaseUrl";
import {
  buildSdkRequestHeaders,
  isOpencodeEndpoint,
} from "./providerRequestHeaders";

export type ProviderProbeHealth = "ok" | "warn" | "error";

export type ProviderProbeInputIssue = "missing_base_url" | "missing_api_key";

export type ProviderProbeUnavailableReason = "unavailable";

export type ProviderProbeClassification = {
  health: ProviderProbeHealth;
  latencyMs: number;
  statusCode: number;
  modelCount?: number;
  modelVerified?: boolean;
  error?: string;
};

/** Minimal bridge surface needed to probe a provider endpoint. */
export type ProviderProbeFetchBridge = {
  aiFetch?: (
    url: string,
    method?: string,
    headers?: Record<string, string>,
    body?: string,
    providerId?: string,
    skipHostCheck?: boolean,
    followRedirects?: boolean,
    skipTLSVerify?: boolean,
  ) => Promise<{ ok: boolean; status?: number; data: string; error?: string }>;
  aiAllowlistAddHost?: (baseURL: string) => Promise<{ ok: boolean }>;
};

export type ProviderProbeRunResult =
  | { ok: false; reason: ProviderProbeInputIssue | ProviderProbeUnavailableReason }
  | { ok: true; classification: ProviderProbeClassification };

const MAX_ERROR_DETAIL_LENGTH = 160;
const ANTHROPIC_DEFAULT_VERSION = "2023-06-01";
const OPENCODE_PROBE_SESSION_ID = "netcatty-connection-probe";

/**
 * Probe-specific discovery path. Same conventions as model listing, but Google
 * Generative Language exposes `GET /models`, so the settings "Test" button can
 * validate key + connectivity without opening chat.
 */
export function resolveProviderProbeEndpoint(
  style: ProviderStyle,
  presetEndpoint?: string,
): string | undefined {
  if (style === "google") return "/models";
  return STYLE_DEFAULT_MODELS_ENDPOINT[style] ?? presetEndpoint;
}

export function buildProviderProbeUrl(baseURL: string, endpoint: string): string {
  const base = baseURL.replace(/\/+$/, "");
  let path = endpoint.startsWith("/") ? endpoint : `/${endpoint}`;
  // Anthropic-compat: AI SDK style bases already end in /v1; discovery uses
  // /v1/models for Claude Code style bare hosts. Drop the duplicate /v1.
  if (/\/v1$/i.test(base) && /^\/v1(\/|$)/i.test(path)) {
    path = path.replace(/^\/v1/i, "") || "/";
  }
  return `${base}${path.startsWith("/") ? path : `/${path}`}`;
}

/**
 * Derive Ollama's native `/api/show` URL from either an OpenAI-compat `/v1`
 * base URL, a native `/api` base URL, or a bare host origin.
 */
export function buildOllamaShowUrl(baseURL: string): string {
  const normalized = normalizeOllamaSdkBaseURL(baseURL).trim().replace(/\/+$/, "");
  const root = normalized.replace(/\/(?:v1|api)$/i, "");
  return `${root}/api/show`;
}

export function validateProviderProbeInputs(input: {
  baseURL: string;
  apiKey: string;
  providerId: string;
}): { ok: true } | { ok: false; reason: ProviderProbeInputIssue } {
  if (!input.baseURL.trim()) return { ok: false, reason: "missing_base_url" };
  const needsApiKey = input.providerId !== "ollama";
  if (needsApiKey && !input.apiKey.trim()) return { ok: false, reason: "missing_api_key" };
  return { ok: true };
}

/**
 * Parse a `/models` response body into valid model identifiers.
 * Returns `undefined` when the body is missing, invalid JSON, or lacks a
 * recognized `data` or `models` array.
 */
export function extractModelsFromPayload(data: string | undefined): string[] | undefined {
  if (data == null || data.trim() === "") return undefined;
  try {
    const parsed: unknown = JSON.parse(data);
    if (!parsed || typeof parsed !== "object") return undefined;
    const record = parsed as Record<string, unknown>;
    const rawModels = Array.isArray(record.data)
      ? record.data
      : Array.isArray(record.models)
        ? record.models
        : null;
    if (!rawModels) return undefined;

    const ids: string[] = [];
    for (const raw of rawModels) {
      if (!raw || typeof raw !== "object") continue;
      const model = raw as Record<string, unknown>;
      // Prefer `id` (OpenAI/Anthropic/OpenRouter) so display `name` strings
      // never match; fall back to `name` for Google ListModels and native Ollama.
      if (typeof model.id === "string" && model.id.trim().length > 0) {
        ids.push(model.id.trim());
      } else if (typeof model.name === "string" && model.name.trim().length > 0) {
        ids.push(model.name.trim());
      }
    }
    return ids;
  } catch {
    return undefined;
  }
}

function normalizeModelIdForStyle(modelId: string, style: ProviderStyle): string {
  const trimmed = modelId.trim();
  return style === "google" ? trimmed.replace(/^models\//, "") : trimmed;
}

function catalogContainsModel(
  catalogIds: readonly string[],
  modelId: string,
  style: ProviderStyle,
): boolean {
  const trimmed = modelId.trim();
  const normalizedTarget = normalizeModelIdForStyle(trimmed, style);
  if (!normalizedTarget) return false;
  for (const rawId of catalogIds) {
    if (rawId === trimmed) return true;
    if (style === "google" && rawId.replace(/^models\//, "") === normalizedTarget) {
      return true;
    }
  }
  return false;
}

function truncateErrorText(text: string): string {
  const normalized = text.replace(/\s+/g, " ").trim();
  if (normalized.length <= MAX_ERROR_DETAIL_LENGTH) return normalized;
  return `${normalized.slice(0, MAX_ERROR_DETAIL_LENGTH - 3).trimEnd()}...`;
}

function looksLikeHtml(data: string | undefined): boolean {
  if (!data) return false;
  const start = data.trimStart().slice(0, 200).toLowerCase();
  return start.startsWith("<!doctype html")
    || start.startsWith("<html")
    || start.startsWith("<head")
    || start.startsWith("<body");
}

function extractNestedErrorString(value: unknown): string | undefined {
  if (typeof value === "string" && value.trim().length > 0) {
    return value.trim();
  }
  if (!value || typeof value !== "object") return undefined;
  const obj = value as Record<string, unknown>;
  for (const key of ["message", "detail", "error", "type"]) {
    const candidate = obj[key];
    if (typeof candidate === "string" && candidate.trim().length > 0) {
      return candidate.trim();
    }
  }
  return undefined;
}

function extractJsonErrorMessage(
  data: string | undefined,
  options: { requireErrorField: boolean },
): string | undefined {
  if (!data || !data.trim()) return undefined;
  try {
    const parsed: unknown = JSON.parse(data);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return undefined;
    const record = parsed as Record<string, unknown>;
    if (record.error != null) {
      const fromError = extractNestedErrorString(record.error);
      if (fromError) return truncateErrorText(fromError);
    }
    if (options.requireErrorField) return undefined;

    const fromMessage = extractNestedErrorString(record.message);
    if (fromMessage) return truncateErrorText(fromMessage);
    const fromDetail = extractNestedErrorString(record.detail);
    if (fromDetail) return truncateErrorText(fromDetail);
    return undefined;
  } catch {
    return undefined;
  }
}

/**
 * Extract a concise, user-facing error message from a failed probe response.
 * Parses JSON error envelopes from OpenAI, Anthropic, Google, Ollama, and
 * common proxies while avoiding dumping raw HTML error pages.
 */
export function extractProbeErrorDetail(
  data: string | undefined,
  status: number,
  fallbackError?: string,
): string {
  if (fallbackError && fallbackError.trim()) {
    return truncateErrorText(fallbackError);
  }
  const fromJson = extractJsonErrorMessage(data, { requireErrorField: false });
  if (fromJson) return fromJson;

  if (data && data.trim() && !looksLikeHtml(data)) {
    const plain = truncateErrorText(data);
    if (status && !plain.includes(String(status))) {
      return truncateErrorText(`HTTP ${status}: ${plain}`);
    }
    return plain;
  }
  return status ? `HTTP ${status}` : "Request failed";
}

function isMaxTokensUnsupportedError(
  data: string | undefined,
  error: string | undefined,
): boolean {
  const combined = `${error ?? ""}\n${data ?? ""}`;
  if (!/\bmax_tokens\b/i.test(combined)) return false;
  if (/(model_not_found|model\b[^.\n]*\b(?:not found|does not exist))/i.test(combined)) {
    return false;
  }
  return /\bmax_completion_tokens\b/i.test(combined)
    || /\b(?:unsupported|not supported|unrecognized|invalid)\b/i.test(combined);
}

function hasHeader(headers: Record<string, string>, name: string): boolean {
  const lower = name.toLowerCase();
  return Object.keys(headers).some((key) => key.toLowerCase() === lower);
}

function buildModelProbeHeaders(
  style: ProviderStyle,
  apiKey: string,
  customHeaders: Record<string, string> | undefined,
  baseURL: string,
  includeJsonContentType: boolean,
): Record<string, string> {
  const extraHeaders = buildSdkRequestHeaders(
    { baseURL, customHeaders },
    isOpencodeEndpoint(baseURL) ? OPENCODE_PROBE_SESSION_ID : undefined,
  );
  const headers = buildModelDiscoveryHeaders(style, apiKey, extraHeaders, baseURL);
  if (style === "anthropic" && !hasHeader(headers, "anthropic-version")) {
    headers["anthropic-version"] = ANTHROPIC_DEFAULT_VERSION;
  }
  if (includeJsonContentType && !hasHeader(headers, "content-type")) {
    headers["Content-Type"] = "application/json";
  }
  return headers;
}

/**
 * Map a lightweight `/models` (or equivalent) probe response to green / yellow / red.
 * Yellow covers slow-but-successful replies, empty model catalogs, and HTTP 404
 * (gateways that work for chat without exposing a models listing route).
 */
export function classifyProviderProbeResponse(input: {
  ok: boolean;
  status: number;
  latencyMs: number;
  data?: string;
  error?: string;
  slowThresholdMs?: number;
}): ProviderProbeClassification {
  const slowThresholdMs = input.slowThresholdMs ?? 3000;
  const base = {
    latencyMs: input.latencyMs,
    statusCode: input.status,
    ...(input.error ? { error: input.error } : {}),
  };

  if (input.status === 404) {
    return {
      ...base,
      health: "warn",
      error: input.error || "Model list not available (HTTP 404)",
    };
  }

  if (!input.ok || input.status < 200 || input.status >= 300) {
    return {
      ...base,
      health: "error",
      error: extractProbeErrorDetail(input.data, input.status, input.error),
    };
  }

  const models = extractModelsFromPayload(input.data);
  if (models === undefined) {
    return {
      ...base,
      health: "warn",
      error: "Unexpected response body",
    };
  }
  const modelCount = models.length;
  if (modelCount === 0 || input.latencyMs >= slowThresholdMs) {
    return {
      ...base,
      health: "warn",
      modelCount,
    };
  }
  return {
    ...base,
    health: "ok",
    modelCount,
  };
}

function classifyModelProbeResponse(input: {
  ok: boolean;
  status: number;
  latencyMs: number;
  data?: string;
  error?: string;
  modelCount?: number;
  slowThresholdMs?: number;
}): ProviderProbeClassification {
  const slowThresholdMs = input.slowThresholdMs ?? 3000;
  const base = {
    latencyMs: input.latencyMs,
    statusCode: input.status,
    ...(input.modelCount && input.modelCount > 0 ? { modelCount: input.modelCount } : {}),
  };

  if (!input.ok || input.status < 200 || input.status >= 300) {
    return {
      ...base,
      health: "error",
      error: extractProbeErrorDetail(input.data, input.status, input.error),
    };
  }

  if (looksLikeHtml(input.data)) {
    return {
      ...base,
      health: "error",
      error: "Unexpected HTML response",
    };
  }

  const embeddedError = extractJsonErrorMessage(input.data, { requireErrorField: true });
  if (embeddedError) {
    return {
      ...base,
      health: "error",
      error: embeddedError,
    };
  }

  return {
    ...base,
    health: input.latencyMs >= slowThresholdMs ? "warn" : "ok",
    modelVerified: true,
  };
}

function resolveModelProbeTarget(input: {
  providerId: string;
  baseURL: string;
  style: ProviderStyle;
  openaiApi?: OpenAIApiFormat;
  modelId: string;
}): {
  baseURL: string;
  style: ProviderStyle;
  openaiApi: OpenAIApiFormat;
} {
  if (Object.hasOwn(PROVIDER_PRESETS, input.providerId)) {
    const providerId = input.providerId as AIProviderId;
    const preset = PROVIDER_PRESETS[providerId];
    if (preset?.fixedProtocol) {
      const protocol = resolveProviderModelProtocol(providerId, input.modelId) ?? "chat";
      const protocolBaseURL = preset.protocolBaseURLs?.[protocol] ?? input.baseURL;
      const protocolStyle: ProviderStyle = protocol === "messages"
        ? "anthropic"
        : protocol === "google"
          ? "google"
          : "openai";
      return {
        baseURL: protocolBaseURL,
        style: protocolStyle,
        openaiApi: protocol === "responses" ? "responses" : "chat",
      };
    }
  }
  return {
    baseURL: input.baseURL,
    style: input.style,
    openaiApi: input.openaiApi === "responses" ? "responses" : "chat",
  };
}

async function probeSpecificModel(input: {
  bridge: ProviderProbeFetchBridge;
  baseURL: string;
  step1BaseURL: string;
  apiKey: string;
  customHeaders?: Record<string, string>;
  providerId: string;
  style: ProviderStyle;
  openaiApi?: OpenAIApiFormat;
  modelId: string;
  skipTLSVerify?: boolean;
  startedAt: number;
  now: () => number;
  slowThresholdMs?: number;
  modelCount?: number;
}): Promise<ProviderProbeClassification> {
  const aiFetch = input.bridge.aiFetch!;
  const target = resolveModelProbeTarget({
    providerId: input.providerId,
    baseURL: input.baseURL,
    style: input.style,
    openaiApi: input.openaiApi,
    modelId: input.modelId,
  });

  if (target.baseURL !== input.step1BaseURL && input.bridge.aiAllowlistAddHost) {
    await input.bridge.aiAllowlistAddHost(target.baseURL);
  }

  const doFetch = (
    url: string,
    method: "GET" | "POST",
    headers: Record<string, string>,
    body?: string,
  ) => aiFetch(
    url,
    method,
    headers,
    body,
    undefined,
    undefined,
    undefined,
    input.skipTLSVerify,
  );

  // Ollama exposes a zero-token metadata endpoint (`POST /api/show`) that
  // verifies model availability without triggering model load or inference.
  if (input.providerId === "ollama" && target.style === "openai") {
    const showUrl = buildOllamaShowUrl(target.baseURL);
    const headers = buildModelProbeHeaders(
      "openai",
      input.apiKey,
      input.customHeaders,
      target.baseURL,
      true,
    );
    const showResult = await doFetch(
      showUrl,
      "POST",
      headers,
      JSON.stringify({ name: input.modelId }),
    );
    const showStatus = showResult.status ?? (showResult.ok ? 200 : 0);
    const missingShowRoute = !showResult.ok
      && (showStatus === 404 || showStatus === 405)
      && !extractJsonErrorMessage(showResult.data, { requireErrorField: true });

    if (!missingShowRoute) {
      return classifyModelProbeResponse({
        ok: showResult.ok,
        status: showStatus,
        latencyMs: Math.max(0, input.now() - input.startedAt),
        data: showResult.data,
        error: showResult.error,
        modelCount: input.modelCount,
        slowThresholdMs: input.slowThresholdMs,
      });
    }
    // Proxy only exposes /v1/* without Ollama's native /api/show route; fall
    // through to the OpenAI-compat probe below.
  }

  if (target.style === "google") {
    const normalizedModel = normalizeModelIdForStyle(input.modelId, "google");
    const url = buildProviderProbeUrl(
      target.baseURL,
      `/models/${encodeURIComponent(normalizedModel)}`,
    );
    const headers = buildModelProbeHeaders(
      "google",
      input.apiKey,
      input.customHeaders,
      target.baseURL,
      false,
    );
    const result = await doFetch(url, "GET", headers);
    return classifyModelProbeResponse({
      ok: result.ok,
      status: result.status ?? (result.ok ? 200 : 0),
      latencyMs: Math.max(0, input.now() - input.startedAt),
      data: result.data,
      error: result.error,
      modelCount: input.modelCount,
      slowThresholdMs: input.slowThresholdMs,
    });
  }

  if (target.style === "anthropic") {
    const anthropicBase = normalizeAnthropicSdkBaseURL(target.baseURL);
    const url = buildProviderProbeUrl(anthropicBase, "/messages");
    const headers = buildModelProbeHeaders(
      "anthropic",
      input.apiKey,
      input.customHeaders,
      anthropicBase,
      true,
    );
    const body = JSON.stringify({
      model: input.modelId,
      max_tokens: 1,
      messages: [{ role: "user", content: "hi" }],
    });
    const result = await doFetch(url, "POST", headers, body);
    return classifyModelProbeResponse({
      ok: result.ok,
      status: result.status ?? (result.ok ? 200 : 0),
      latencyMs: Math.max(0, input.now() - input.startedAt),
      data: result.data,
      error: result.error,
      modelCount: input.modelCount,
      slowThresholdMs: input.slowThresholdMs,
    });
  }

  // OpenAI & OpenAI-compatible (Responses API or Chat Completions)
  const headers = buildModelProbeHeaders(
    "openai",
    input.apiKey,
    input.customHeaders,
    target.baseURL,
    true,
  );
  if (target.openaiApi === "responses") {
    const url = buildProviderProbeUrl(target.baseURL, "/responses");
    const body = JSON.stringify({
      model: input.modelId,
      input: "hi",
      max_output_tokens: 16,
    });
    const result = await doFetch(url, "POST", headers, body);
    return classifyModelProbeResponse({
      ok: result.ok,
      status: result.status ?? (result.ok ? 200 : 0),
      latencyMs: Math.max(0, input.now() - input.startedAt),
      data: result.data,
      error: result.error,
      modelCount: input.modelCount,
      slowThresholdMs: input.slowThresholdMs,
    });
  }

  const url = buildProviderProbeUrl(target.baseURL, "/chat/completions");
  let result = await doFetch(
    url,
    "POST",
    headers,
    JSON.stringify({
      model: input.modelId,
      messages: [{ role: "user", content: "hi" }],
      max_tokens: 1,
    }),
  );
  let status = result.status ?? (result.ok ? 200 : 0);

  // Newer OpenAI reasoning models (o1/o3/gpt-5) reject `max_tokens` in favor
  // of `max_completion_tokens`. Retry once with `max_completion_tokens` so
  // valid reasoning models do not produce a false error.
  if (!result.ok && status === 400 && isMaxTokensUnsupportedError(result.data, result.error)) {
    result = await doFetch(
      url,
      "POST",
      headers,
      JSON.stringify({
        model: input.modelId,
        messages: [{ role: "user", content: "hi" }],
        max_completion_tokens: 16,
      }),
    );
    status = result.status ?? (result.ok ? 200 : 0);
  }

  return classifyModelProbeResponse({
    ok: result.ok,
    status,
    latencyMs: Math.max(0, input.now() - input.startedAt),
    data: result.data,
    error: result.error,
    modelCount: input.modelCount,
    slowThresholdMs: input.slowThresholdMs,
  });
}

/**
 * Run a connectivity and model-availability probe against the provider.
 *
 * Step 1 queries the lightweight `/models` catalog (0 tokens). When `modelId`
 * is unset, this preserves the catalog-reachability check. When `modelId` is
 * set and matches the returned catalog, returns immediately with 0 tokens
 * spent.
 *
 * Step 2 runs an authoritative model check only when `modelId` is set and
 * was not found in Step 1's catalog (or `/models` returned 404/405/501 or an
 * empty/unparseable body). Auth, server, and transport errors from Step 1
 * fail fast without issuing Step 2.
 */
export async function probeProviderConnection(input: {
  bridge: ProviderProbeFetchBridge | undefined;
  baseURL: string;
  apiKey: string;
  customHeaders?: Record<string, string>;
  providerId: string;
  style: ProviderStyle;
  openaiApi?: OpenAIApiFormat;
  modelId?: string;
  presetModelsEndpoint?: string;
  skipTLSVerify?: boolean;
  slowThresholdMs?: number;
  now?: () => number;
}): Promise<ProviderProbeRunResult> {
  const baseURL = input.baseURL.trim();
  const inputCheck = validateProviderProbeInputs({
    baseURL,
    apiKey: input.apiKey,
    providerId: input.providerId,
  });
  if (!inputCheck.ok) return inputCheck;

  const endpoint = resolveProviderProbeEndpoint(input.style, input.presetModelsEndpoint);
  if (!endpoint) return { ok: false, reason: "unavailable" };

  const bridge = input.bridge;
  if (!bridge?.aiFetch) return { ok: false, reason: "unavailable" };

  const now = input.now ?? Date.now;
  const startedAt = now();
  if (bridge.aiAllowlistAddHost) {
    await bridge.aiAllowlistAddHost(baseURL);
  }
  const url = buildProviderProbeUrl(baseURL, endpoint);
  const headers = buildModelDiscoveryHeaders(
    input.style,
    input.apiKey,
    input.customHeaders,
    baseURL,
  );
  const step1 = await bridge.aiFetch(
    url,
    "GET",
    headers,
    undefined,
    undefined,
    undefined,
    undefined,
    input.skipTLSVerify,
  );
  const step1Status = step1.status ?? (step1.ok ? 200 : 0);
  const step1LatencyMs = Math.max(0, now() - startedAt);
  const trimmedModelId = input.modelId?.trim() ?? "";

  if (!trimmedModelId) {
    return {
      ok: true,
      classification: classifyProviderProbeResponse({
        ok: step1.ok,
        status: step1Status,
        latencyMs: step1LatencyMs,
        data: step1.data,
        error: step1.error,
        slowThresholdMs: input.slowThresholdMs,
      }),
    };
  }

  // Step 1 failed: fail fast on network, auth, rate-limit, and server errors.
  // Only proceed to Step 2 when `/models` itself is not exposed (404/405/501).
  if (!step1.ok || step1Status < 200 || step1Status >= 300) {
    const modelsRouteMissing = step1Status === 404 || step1Status === 405 || step1Status === 501;
    if (!modelsRouteMissing) {
      return {
        ok: true,
        classification: {
          health: "error",
          latencyMs: step1LatencyMs,
          statusCode: step1Status,
          error: extractProbeErrorDetail(step1.data, step1Status, step1.error),
        },
      };
    }
    return {
      ok: true,
      classification: await probeSpecificModel({
        bridge,
        baseURL,
        step1BaseURL: baseURL,
        apiKey: input.apiKey,
        customHeaders: input.customHeaders,
        providerId: input.providerId,
        style: input.style,
        openaiApi: input.openaiApi,
        modelId: trimmedModelId,
        skipTLSVerify: input.skipTLSVerify,
        startedAt,
        now,
        slowThresholdMs: input.slowThresholdMs,
      }),
    };
  }

  // Step 1 succeeded: if the model is present in the catalog, we're done (0 tokens).
  const catalogIds = extractModelsFromPayload(step1.data);
  if (catalogIds && catalogIds.length > 0 && catalogContainsModel(catalogIds, trimmedModelId, input.style)) {
    const slowThresholdMs = input.slowThresholdMs ?? 3000;
    return {
      ok: true,
      classification: {
        health: step1LatencyMs >= slowThresholdMs ? "warn" : "ok",
        latencyMs: step1LatencyMs,
        statusCode: step1Status,
        modelCount: catalogIds.length,
        modelVerified: true,
      },
    };
  }

  // Model not listed in catalog (typo/invalid model, paginated list, custom alias,
  // or empty/unexpected `/models` body): verify authoritatively against the provider.
  return {
    ok: true,
    classification: await probeSpecificModel({
      bridge,
      baseURL,
      step1BaseURL: baseURL,
      apiKey: input.apiKey,
      customHeaders: input.customHeaders,
      providerId: input.providerId,
      style: input.style,
      openaiApi: input.openaiApi,
      modelId: trimmedModelId,
      skipTLSVerify: input.skipTLSVerify,
      startedAt,
      now,
      slowThresholdMs: input.slowThresholdMs,
      modelCount: catalogIds?.length,
    }),
  };
}

