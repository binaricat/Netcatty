/**
 * Shared types for AI settings sub-components
 */
import type {
  AIProviderId,
  ExternalAgentConfig,
  ProviderAdvancedParams,
  OpenAIApiFormat,
  ProviderStyle,
} from "../../../../infrastructure/ai/types";

export type CodexIntegrationState =
  | "connected_chatgpt"
  | "connected_api_key"
  | "connected_custom_config"
  | "not_logged_in"
  | "unknown";

export interface CodexCustomProviderConfig {
  providerName: string;
  displayName: string;
  baseUrl: string | null;
  envKey: string | null;
  envKeyPresent: boolean;
  hasHardcodedApiKey: boolean;
  model: string | null;
  modelCatalogModels?: string[];
  authHash: string | null;
}

export interface CodexIntegrationStatus {
  state: CodexIntegrationState;
  isConnected: boolean;
  rawOutput: string;
  exitCode: number | null;
  customConfig?: CodexCustomProviderConfig | null;
}

export interface CodexAppServerStatus {
  available: boolean;
  checking?: boolean;
  error?: string;
}

export type CodexLoginState = "running" | "success" | "error" | "cancelled";

export interface CodexLoginSession {
  sessionId: string;
  state: CodexLoginState;
  url: string | null;
  output: string;
  error: string | null;
  exitCode: number | null;
  codexPath?: string | null;
}

export interface AgentPathInfo {
  path: string | null;
  binPath?: string | null;
  version: string | null;
  available: boolean;
  /** True when the user's Cursor Agent CLI is on PATH or logged in. */
  installed?: boolean;
  authenticated?: boolean;
  authSource?: string | null;
  cliEmail?: string | null;
  cliBinPath?: string | null;
  /** True when local Cursor Agent CLI is logged in (subscription session). */
  cliLoginOk?: boolean;
  /** True when settings or env API key is present. */
  apiKeyOk?: boolean;
  /** True when @cursor/sdk platform package is importable. */
  sdkInstalled?: boolean;
}

/** User-environment Cursor Agent CLI, not Netcatty's bundled @cursor/sdk. */
export function isCursorRuntimeInstalled(pathInfo: AgentPathInfo | null | undefined): boolean {
  return Boolean(pathInfo?.cliBinPath || pathInfo?.cliLoginOk);
}

/** Mode-aware Cursor availability for Settings enablement. */
export function isCursorAvailableForMode(
  pathInfo: AgentPathInfo | null | undefined,
  mode: "api-key" | "cli-login",
  options?: { hasStoredApiKey?: boolean },
): boolean {
  if (!pathInfo) return false;
  if (mode === "cli-login") {
    return Boolean(pathInfo.cliLoginOk || pathInfo.authSource === "cli-login");
  }
  const hasKey = Boolean(
    options?.hasStoredApiKey
    || pathInfo.apiKeyOk
    || pathInfo.authSource === "settings"
    || pathInfo.authSource === "CURSOR_API_KEY",
  );
  // Missing sdkInstalled means the probe has not filled it yet. API-key mode
  // uses Netcatty's bundled SDK and must not wait for Cursor.app.
  const sdkOk = pathInfo.sdkInstalled !== undefined
    ? Boolean(pathInfo.sdkInstalled)
    : true;
  return hasKey && sdkOk;
}

export interface UserSkillStatusItem {
  id: string;
  slug: string;
  directoryName: string;
  directoryPath: string;
  skillPath: string;
  name: string;
  description: string;
  status: "ready" | "warning";
  warnings: string[];
}

export interface UserSkillsStatusResult {
  ok: boolean;
  directoryPath?: string;
  readyCount?: number;
  warningCount?: number;
  skills?: UserSkillStatusItem[];
  warnings?: string[];
  error?: string;
}

export interface ProviderFormState {
  name: string;
  apiKey: string;
  baseURL: string;
  defaultModel: string;
  contextWindow: string;
  modelContextWindows: Record<string, number>;
  skipTLSVerify: boolean;
  advancedParams: ProviderAdvancedParams;
  style: ProviderStyle | "";  // "" means inherit-from-providerId
  openaiApi: OpenAIApiFormat;
  iconId: string;             // "" means no built-in pick (fall back to providerId)
  iconDataUrl: string;        // "" means no upload override
}

export type { DiscoveredModel as FetchedModel } from "../../../../infrastructure/ai/discoveredModelMetadata";

export interface FetchBridge {
  aiFetch?: (url: string, method?: string, headers?: Record<string, string>, body?: string, providerId?: string, skipHostCheck?: boolean, followRedirects?: boolean, skipTLSVerify?: boolean) => Promise<{ ok: boolean; status?: number; data: string; error?: string }>;
  aiAllowlistAddHost?: (baseURL: string) => Promise<{ ok: boolean }>;
}

export interface NetcattyAiBridge {
  aiDiscoverAgents?: (options?: { refreshShellEnv?: boolean; apiKeyPresent?: boolean }) => Promise<Array<AgentPathInfo & { command: string }>>;
  aiPrewarmShellEnv?: () => Promise<{ ok: boolean; error?: string }>;
  aiCodexGetIntegration?: (options?: { refreshShellEnv?: boolean; validateChatGptAuth?: boolean; codexPath?: string; agentEnv?: Record<string, string> }) => Promise<CodexIntegrationStatus>;
  aiCodexStartLogin?: (options?: { codexPath?: string; agentEnv?: Record<string, string> }) => Promise<{ ok: boolean; session?: CodexLoginSession; error?: string }>;
  aiCodexGetLoginSession?: (sessionId: string) => Promise<{ ok: boolean; session?: CodexLoginSession; error?: string }>;
  aiCodexCancelLogin?: (sessionId: string) => Promise<{ ok: boolean; found?: boolean; session?: CodexLoginSession; error?: string }>;
  aiCodexLogout?: (options?: { codexPath?: string; agentEnv?: Record<string, string> }) => Promise<{ ok: boolean; state?: CodexIntegrationState; isConnected?: boolean; rawOutput?: string; logoutOutput?: string; error?: string }>;
  aiResolveCli?: (params: { command: string; customPath?: string; refreshShellEnv?: boolean; apiKeyPresent?: boolean }) => Promise<AgentPathInfo>;
  aiSdkAgentListModels?: (sdkBackend: string, cwd?: string, providerId?: string, chatSessionId?: string, agentEnv?: Record<string, string>, agentCommand?: string, codexRuntime?: 'sdk' | 'app-server', force?: boolean, cacheOnly?: boolean) => Promise<{ ok: boolean; models?: Array<{ id: string; name: string; description?: string; thinkingLevels?: string[]; defaultThinkingLevel?: string }>; currentModelId?: string | null; warning?: string; source?: 'live' | 'last-known-good'; fetchedAt?: string; error?: string }>;
  codexAppServerGetStatus?: (agentCommand?: string, agentEnv?: Record<string, string>) => Promise<{ ok: boolean; available: boolean; error?: string }>;
  aiUserSkillsGetStatus?: () => Promise<UserSkillsStatusResult>;
  aiUserSkillsOpenFolder?: () => Promise<UserSkillsStatusResult>;
  aiSkillsCliGetInvocation?: () => Promise<{
    ok: boolean;
    skillPath?: string | null;
    commandPrefix?: string;
    launcherPath?: string | null;
    usesLauncher?: boolean;
    error?: string;
  }>;
  openExternal?: (url: string) => Promise<void>;
  externalMcpGetStatus?: () => Promise<Record<string, unknown>>;
  externalMcpSetEnabled?: (enabled: boolean) => Promise<Record<string, unknown>>;
  externalMcpSetConfig?: (config: {
    mode?: 'temporary' | 'persistent';
    idleTimeoutMinutes?: number;
    sessionIdleTimeoutMinutes?: number;
    redaction?: import("../../../../application/state/useExternalMcpToggleState").ExternalMcpRedactionSettings;
    httpEnabled?: boolean;
    httpPort?: number;
    httpAllowCustomBind?: boolean;
    httpListenAddress?: string;
    httpClientHost?: string;
    rotateHttpToken?: boolean;
  }) => Promise<Record<string, unknown>>;
  externalMcpGetUniversalSetupPrompt?: () => Promise<{
    ok: boolean;
    prompt?: string;
    error?: string | null;
  }>;
  externalMcpCodexGetStatus?: () => Promise<Record<string, unknown>>;
  externalMcpCodexAdd?: () => Promise<Record<string, unknown>>;
  externalMcpClaudeGetStatus?: () => Promise<Record<string, unknown>>;
  externalMcpClaudeAdd?: () => Promise<Record<string, unknown>>;
  externalMcpGrokGetStatus?: () => Promise<Record<string, unknown>>;
  externalMcpGrokAdd?: () => Promise<Record<string, unknown>>;
}

// Agent default configs for registration in externalAgents
export const AGENT_DEFAULTS: Record<string, Omit<ExternalAgentConfig, "id" | "command" | "enabled">> = {
  codex: {
    name: "Codex CLI",
    args: ["exec", "--full-auto", "--json", "{prompt}"],
    icon: "openai",
    sdkBackend: "codex",
  },
  claude: {
    name: "Claude Code",
    args: ["-p", "--output-format", "text", "{prompt}"],
    icon: "claude",
    sdkBackend: "claude",
  },
  copilot: {
    name: "GitHub Copilot CLI",
    args: ["-p", "{prompt}"],
    icon: "copilot",
    sdkBackend: "copilot",
  },
  cursor: {
    name: "Cursor",
    args: ["{prompt}"],
    icon: "cursor",
    sdkBackend: "cursor",
  },
  codebuddy: {
    name: "CodeBuddy Code",
    args: [],
    icon: "codebuddy",
    sdkBackend: "codebuddy",
  },
  opencode: {
    name: "OpenCode",
    args: [],
    icon: "opencode",
    sdkBackend: "opencode",
  },
  grok: {
    name: "Grok Build",
    args: [],
    icon: "grok",
    sdkBackend: "grok",
  },
  agy: {
    name: "Antigravity CLI",
    args: [],
    icon: "agy",
    sdkBackend: "agy",
  },
  mimo: {
    name: "MiMo Code",
    args: [],
    icon: "mimo",
    sdkBackend: "mimo",
  },
};

// ---------------------------------------------------------------------------
// Bridge helpers
// ---------------------------------------------------------------------------

export function getBridge(): NetcattyAiBridge | undefined {
  return (window as unknown as { netcatty?: NetcattyAiBridge }).netcatty;
}

export function getFetchBridge(): FetchBridge | undefined {
  return (window as unknown as { netcatty?: FetchBridge }).netcatty;
}

export function normalizeCodexBridgeError(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error);
  if (message.includes("No handler registered for 'netcatty:ai:codex:")) {
    return "Codex main-process handlers are not loaded yet. Fully restart Netcatty, or restart the Electron dev process, then try again.";
  }
  return message;
}

// ---------------------------------------------------------------------------
// Provider icon helper
// ---------------------------------------------------------------------------

export type SettingsIconId = AIProviderId | "claude" | "copilot" | "codebuddy" | "opencode";

export const SETTINGS_ICON_PATHS: Record<SettingsIconId, string> = {
  hualong: "/ai/providers/hualong-ai.png",
  zhenapi: "/ai/providers/zhenapi.svg",
  marucode: "/ai/providers/marucode.png",
  openai: "/ai/providers/openai.svg",
  anthropic: "/ai/providers/anthropic.svg",
  claude: "/ai/agents/claude.svg",
  copilot: "/ai/agents/copilot.svg",
  codebuddy: "/ai/agents/codebuddy.svg",
  opencode: "/ai/agents/opencode.svg",
  google: "/ai/providers/google.svg",
  ollama: "/ai/providers/ollama.svg",
  openrouter: "/ai/providers/openrouter.svg",
  "opencode-go": "/ai/providers/opencode-go.svg",
  qwen: "/ai/providers/qwen.svg",
  deepseek: "/ai/providers/deepseek.svg",
  kimi: "/ai/providers/kimi.svg",
  zhipu: "/ai/providers/zhipu.svg",
  doubao: "/ai/providers/doubao.svg",
  mimo: "/ai/providers/xiaomi.svg",
  custom: "/ai/providers/custom.svg",
};

export const SETTINGS_ICON_COLORS: Record<SettingsIconId, string> = {
  hualong: "border border-border/60 bg-white p-0.5",
  zhenapi: "bg-[#0E100B]",
  marucode: "border border-border/60 bg-[#FFF9EC]",
  openai: "bg-emerald-600",
  anthropic: "bg-orange-600",
  claude: "bg-orange-600",
  copilot: "border border-zinc-300 bg-white",
  codebuddy: "bg-indigo-600",
  opencode: "bg-teal-600",
  google: "bg-blue-600",
  ollama: "bg-purple-600",
  openrouter: "bg-pink-600",
  "opencode-go": "bg-[#131010]",
  qwen: "bg-[#615CED]",
  deepseek: "bg-[#4D6BFE]",
  kimi: "bg-zinc-800",
  zhipu: "bg-[#3859FF]",
  doubao: "bg-[#0066FF]",
  mimo: "bg-[#FF6900]",
  custom: "bg-zinc-600",
};

/**
 * Built-in icons that already carry their own full-color brand background.
 * They render without the monochrome invert filter and fill the badge.
 */
export const FULL_COLOR_PROVIDER_ICONS: ReadonlySet<SettingsIconId> = new Set(["hualong", "zhenapi", "marucode", "opencode-go"]);

// ---------------------------------------------------------------------------
// Extra brand icons (lobe-icons subset, MIT) for ProviderConfig.iconId
// See public/ai/providers/NOTICE.md for attribution.
// ---------------------------------------------------------------------------

export interface BuiltinProviderIcon {
  /** Identifier stored as ProviderConfig.iconId. */
  id: string;
  /** Display label shown in the icon picker. */
  label: string;
  /** Suggested display name when picking this preset (auto-fills ProviderConfig.name). */
  name: string;
  /** Absolute URL of the SVG/PNG asset. */
  path: string;
  /** Background tint applied behind the glyph. */
  bgColor: string;
  /** True when the asset already carries full-color branding and should not be monochrome-inverted. */
  fullColor?: boolean;
}

export const BUILTIN_PROVIDER_ICONS: BuiltinProviderIcon[] = [
  { id: "hualong", label: "HuaLongAI", name: "HuaLongAI", path: "/ai/providers/hualong-ai.png", bgColor: "border border-border/60 bg-white p-0.5", fullColor: true },
  { id: "zhenapi", label: "ZhenAPI", name: "ZhenAPI", path: "/ai/providers/zhenapi.svg", bgColor: "bg-[#0E100B]", fullColor: true },
  { id: "marucode", label: "MaruCode", name: "MaruCode", path: "/ai/providers/marucode.png", bgColor: "border border-border/60 bg-[#FFF9EC]", fullColor: true },
  { id: "anthropic", label: "Anthropic", name: "Anthropic", path: "/ai/providers/anthropic.svg", bgColor: "bg-orange-600" },
  { id: "openai", label: "OpenAI", name: "OpenAI", path: "/ai/providers/openai.svg", bgColor: "bg-emerald-600" },
  { id: "google", label: "Google", name: "Google", path: "/ai/providers/google.svg", bgColor: "bg-blue-600" },
  { id: "ollama", label: "Ollama", name: "Ollama", path: "/ai/providers/ollama.svg", bgColor: "bg-purple-600" },
  { id: "openrouter", label: "OpenRouter", name: "OpenRouter", path: "/ai/providers/openrouter.svg", bgColor: "bg-pink-600" },
  { id: "deepseek", label: "DeepSeek", name: "DeepSeek", path: "/ai/providers/deepseek.svg", bgColor: "bg-[#4D6BFE]" },
  { id: "moonshot", label: "Moonshot", name: "Moonshot", path: "/ai/providers/moonshot.svg", bgColor: "bg-zinc-800" },
  { id: "kimi", label: "Kimi", name: "Kimi", path: "/ai/providers/kimi.svg", bgColor: "bg-zinc-800" },
  { id: "qwen", label: "Qwen / 通义", name: "Qwen", path: "/ai/providers/qwen.svg", bgColor: "bg-[#615CED]" },
  { id: "zhipu", label: "Zhipu / 智谱", name: "Zhipu", path: "/ai/providers/zhipu.svg", bgColor: "bg-[#3859FF]" },
  { id: "doubao", label: "Doubao / 豆包", name: "Doubao", path: "/ai/providers/doubao.svg", bgColor: "bg-[#0066FF]" },
  { id: "xiaomi", label: "Xiaomi / 小米", name: "Xiaomi MiMo", path: "/ai/providers/xiaomi.svg", bgColor: "bg-[#FF6900]" },
  { id: "mistral", label: "Mistral", name: "Mistral", path: "/ai/providers/mistral.svg", bgColor: "bg-[#FA520F]" },
  { id: "cohere", label: "Cohere", name: "Cohere", path: "/ai/providers/cohere.svg", bgColor: "bg-[#39594D]" },
  { id: "grok", label: "Grok / xAI", name: "Grok", path: "/ai/providers/grok.svg", bgColor: "bg-zinc-900" },
  { id: "perplexity", label: "Perplexity", name: "Perplexity", path: "/ai/providers/perplexity.svg", bgColor: "bg-[#1F8A8C]" },
  { id: "groq", label: "Groq", name: "Groq", path: "/ai/providers/groq.svg", bgColor: "bg-[#F55036]" },
  { id: "huggingface", label: "Hugging Face", name: "Hugging Face", path: "/ai/providers/huggingface.svg", bgColor: "bg-[#FF9D00]" },
];

export const BUILTIN_PROVIDER_ICON_BY_ID: Record<string, BuiltinProviderIcon> =
  Object.fromEntries(BUILTIN_PROVIDER_ICONS.map((icon) => [icon.id, icon]));
