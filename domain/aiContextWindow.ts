// A fallback for unidentified models only. Never persist it as a discovered limit.
export const DEFAULT_CONTEXT_WINDOW_TOKENS = 1_000_000;

// Only validate new settings against this minimum. Preserve smaller provider
// windows and existing overrides when reading stored configuration.
export const MIN_MANUAL_CONTEXT_WINDOW_TOKENS = 32_000;

export interface ResolveContextWindowInput {
  provider?: {
    contextWindow?: number;
    modelContextWindows?: Record<string, number>;
  } | null;
  modelId?: string | null;
  defaultContextWindow?: number;
}

export interface ResolvedContextWindow {
  contextWindow: number;
  source: 'manual' | 'discovered' | 'reference' | 'default';
}

export function sanitizeContextWindow(value: unknown): number | undefined {
  if (typeof value !== 'string' && typeof value !== 'number') return undefined;
  const tokens = Number(value);
  return Number.isSafeInteger(tokens) && tokens > 0 ? tokens : undefined;
}

// Only list exceptions to the general window. Match whole model IDs and
// put smaller variants before broad series. Provider metadata takes priority.
const SERIES_WINDOWS: readonly [vendor: string, model: RegExp, tokens: number][] = [
  // OpenAI model cards: https://developers.openai.com/api/docs/models
  ['openai', /^gpt-3\.5-turbo$/, 16_385],
  ['openai', /^gpt-4$/, 8_192],
  ['openai', /^(?:gpt-4o(?:-mini)?|chatgpt-4o-latest|gpt-4-turbo|gpt-4\.5-preview)$/, 128_000],
  ['openai', /^gpt-4\.1(?:-mini|-nano)?$/, 1_047_576],
  ['openai', /^gpt-5(?:\.[123])?-(?:chat-latest|codex-spark)$/, 128_000],
  ['openai', /^gpt-5(?:\.\d+)?-(?:mini|nano|codex(?:-mini|-max)?)$/, 400_000],
  ['openai', /^gpt-5(?:\.[0-3])?(?:-pro)?$/, 400_000],
  ['openai', /^gpt-(?:5\.[4-9]|6(?:\.\d+)?)(?:-(?:astra|sol|luna|terra|pro))?$/, 1_050_000],
  ['openai', /^gpt-oss-(?:20|120)b$/, 131_072],
  ['openai', /^o1-(?:mini|preview)$/, 128_000],
  ['openai', /^(?:o[13](?:-pro)?|o[34]-mini|codex-mini-latest)$/, 200_000],
  // Codex 0.144.3 uses 272K by default. Its 1M maximum requires an explicit override.
  ['openai', /^codex[ -]auto[ -]review$/, 272_000],
  ['anthropic', /^claude-(?:haiku|sonnet|opus)-(?:3(?:-\d+)?|4(?:-[15])?)$/, 200_000],
  ['google', /^gemini-(?:(?:2\.[05]|3(?:\.\d+)?)-(?:pro|flash|flash-lite)|4-argon)(?:-preview)?$/, 1_048_576],
  ['deepseek', /^deepseek-(?:r1|v3)(?:\.\d+)?(?:-\d{4})?$/, 128_000],
  ['deepseek', /^deepseek-(?:flash|v4(?:\.\d+)?-(?:flash|pro))$/, 1_048_576],
  ['qwen', /^qwen-max(?:-latest)?$/, 32_768],
  ['qwen', /^qwen-coder-plus(?:-latest)?$/, 131_072],
  ['qwen', /^qwen3(?:\.6)?-(?:max(?:-preview)?|coder-next)$/, 262_144],
  ['z-ai', /^glm-4\.5(?:-air)?$/, 128_000],
  ['z-ai', /^glm-(?:4\.[67]|5(?:\.1)?)(?:-flash|-turbo)?$/, 200_000],
  ['moonshotai', /^kimi-k2-(?:instruct|0711-preview)$/, 131_072],
  ['moonshotai', /^kimi-k2(?:\.[5-9](?:-code)?|-(?:thinking|instruct-0905|0905-preview))$/, 262_144],
  ['bytedance', /^doubao-seed-2-0-(?:pro|lite|mini|code-preview)-\d{6}$/, 256_000],
  ['bytedance', /^doubao-seed-2-1-(?:pro|turbo)-260628$/, 256_000],
  ['xiaomi', /^mimo-v2-flash$/, 262_144],
  ['xiaomi', /^mimo-v2\.6-(?:pro|flash)$/, 1_048_576],
  ['minimax', /^minimax-m2(?:\.[157])?$/, 200_000],
  ['tencent', /^hy3$/, 256_000],
  ['x-ai', /^grok-4\.7(?:-fast)?$/, 500_000],
  ['mistralai', /^(?:codestral|mistral-medium-3\.1|mistral-nemo)(?:-latest)?$/, 128_000],
  ['mistralai', /^(?:devstral(?:-small)?-2|mistral-(?:large-3|medium-3\.5|small-4))$/, 256_000],
  ['meta-llama', /^llama-?3\.[123](?:-\d+b(?:-instruct)?)?$/, 131_072],
];

function referenceWindow(modelId: string): number | undefined {
  const raw = modelId.toLowerCase().replace(/^opencode-go\//, '').replace(/^models\//, 'google/');
  const slash = raw.indexOf('/');
  const vendor = slash < 0 ? undefined : raw.slice(0, slash)
    .replace(/^deepseek-ai$/, 'deepseek').replace(/^zhipuai$/, 'z-ai').replace(/^xai$/, 'x-ai');
  const id = raw.slice(slash + 1)
    .replace(/-20\d{2}-?\d{2}-?\d{2}$/, '')
    .replace(/^gpt[ -](astra|sol|luna|terra)[ -]?(\d+(?:\.\d+)?)$/, 'gpt-$2-$1')
    .replace(/^gpt[ -](\d+(?:\.\d+)?) (astra|sol|luna|terra)$/, 'gpt-$1-$2')
    .replace(/^claude-(\d(?:[.-]\d+)?)-(\w+)$/, 'claude-$2-$1')
    .replace(/^(claude-\w+-\d)\./, '$1-');
  const moonshot = /^moonshot-v1-(8|32|128)k$/.exec(id);
  if (moonshot && (!vendor || vendor === 'moonshotai')) return Number(moonshot[1]) * 1024;
  return SERIES_WINDOWS.find(([owner, pattern]) => (!vendor || vendor === owner) && pattern.test(id))?.[2];
}

export function resolveContextWindowWithSource({
  provider, modelId, defaultContextWindow,
}: ResolveContextWindowInput): ResolvedContextWindow {
  const manual = sanitizeContextWindow(provider?.contextWindow);
  if (manual != null) return { contextWindow: manual, source: 'manual' };

  const id = modelId?.trim();
  const discovered = id ? sanitizeContextWindow(provider?.modelContextWindows?.[id]) : undefined;
  const reference = discovered == null && id ? referenceWindow(id) : undefined;
  const contextWindow = discovered ?? reference
    ?? sanitizeContextWindow(defaultContextWindow) ?? DEFAULT_CONTEXT_WINDOW_TOKENS;
  return {
    contextWindow,
    source: discovered != null ? 'discovered' : reference != null ? 'reference' : 'default',
  };
}

export function resolveContextWindow(input: ResolveContextWindowInput): number {
  return resolveContextWindowWithSource(input).contextWindow;
}
