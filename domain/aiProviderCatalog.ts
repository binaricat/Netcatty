import type { AIProviderId, ProviderPreset } from '../infrastructure/ai/types';

export type ProviderCatalogCategory =
  | 'sponsor'
  | 'official'
  | 'gateway'
  | 'cn'
  | 'local_custom';

export type ProviderPickerTab = 'all' | ProviderCatalogCategory;

export const PROVIDER_CATALOG_CATEGORY_ORDER: readonly ProviderCatalogCategory[] = [
  'sponsor',
  'official',
  'gateway',
  'cn',
  'local_custom',
];

export interface ProviderCatalogEntry {
  providerId: AIProviderId;
  category: ProviderCatalogCategory;
  /** Short domain or endpoint label shown beneath the provider name. */
  domain: string;
  /** Additional ASCII search tokens (model families, company names, protocol aliases). */
  aliases: readonly string[];
  /** Optional i18n key for localized display name; falls back to PROVIDER_PRESETS[id].name. */
  nameKey?: string;
  /** Optional i18n key for short subtitle shown when no domain is displayed (or alongside it). */
  subtitleKey?: string;
  /** Sponsor spotlight metadata. */
  isSponsor?: boolean;
  sponsorUrl?: string;
  sponsorBadgeKey?: string;
  sponsorTaglineKey?: string;
  sponsorDescriptionKey?: string;
  sponsorCtaKey?: string;
  sponsorHighlights?: readonly string[];
}

export const PROVIDER_CATALOG: readonly ProviderCatalogEntry[] = [
  {
    providerId: 'hualong',
    category: 'sponsor',
    domain: 'api.hualong.online',
    aliases: ['hualong', 'hualongai', 'hualong-ai', 'codex', 'claude', 'deepseek', 'relay', 'sponsor', 'partner', 'openai'],
    nameKey: 'ai.providers.sponsor.hualong.name',
    isSponsor: true,
    sponsorUrl: 'https://netcatty.hualong-ai.com/',
    sponsorBadgeKey: 'ai.providers.sponsor.hualong.badge',
    sponsorTaglineKey: 'ai.providers.sponsor.hualong.tagline',
    sponsorDescriptionKey: 'ai.providers.sponsor.hualong.description',
    sponsorCtaKey: 'ai.providers.sponsor.hualong.cta',
    sponsorHighlights: ['Codex', 'DeepSeek', 'Claude', 'SLA > 99.2%'],
  },
  {
    providerId: 'zhenapi',
    category: 'sponsor',
    domain: 'api.zhenapi.ai',
    aliases: ['zhenapi', 'zhen-api', 'claude', 'codex', 'gpt', 'gemini', 'grok', 'deepseek', 'glm', 'relay', 'gateway', 'sponsor', 'partner', 'openai'],
    nameKey: 'ai.providers.sponsor.zhenapi.name',
    isSponsor: true,
    sponsorUrl: 'https://zhenapi.ai/p/netcatty',
    sponsorBadgeKey: 'ai.providers.sponsor.zhenapi.badge',
    sponsorTaglineKey: 'ai.providers.sponsor.zhenapi.tagline',
    sponsorDescriptionKey: 'ai.providers.sponsor.zhenapi.description',
    sponsorCtaKey: 'ai.providers.sponsor.zhenapi.cta',
    sponsorHighlights: ['Claude', 'Codex / GPT', 'Gemini', 'DeepSeek'],
  },
  {
    providerId: 'marucode',
    category: 'sponsor',
    domain: 'api.muteki.site',
    aliases: ['marucode', 'maru', 'muteki', 'claude', 'codex', 'gpt', 'websocket', 'relay', 'gateway', 'sponsor', 'partner', 'openai'],
    nameKey: 'ai.providers.sponsor.marucode.name',
    isSponsor: true,
    sponsorUrl: 'https://api.muteki.site/register?aff=NETCATTY',
    sponsorBadgeKey: 'ai.providers.sponsor.marucode.badge',
    sponsorTaglineKey: 'ai.providers.sponsor.marucode.tagline',
    sponsorDescriptionKey: 'ai.providers.sponsor.marucode.description',
    sponsorCtaKey: 'ai.providers.sponsor.marucode.cta',
    sponsorHighlights: ['Codex 0.045x', 'Claude 0.25x', 'WebSocket'],
  },
  {
    providerId: 'openai',
    category: 'official',
    domain: 'api.openai.com',
    aliases: ['gpt', 'chatgpt', 'o1', 'o3', 'o4', 'codex', 'responses'],
  },
  {
    providerId: 'anthropic',
    category: 'official',
    domain: 'api.anthropic.com',
    aliases: ['claude', 'opus', 'sonnet', 'haiku'],
  },
  {
    providerId: 'google',
    category: 'official',
    domain: 'generativelanguage.googleapis.com',
    aliases: ['gemini', 'google ai', 'aistudio', 'vertex'],
  },
  {
    providerId: 'openrouter',
    category: 'gateway',
    domain: 'openrouter.ai',
    aliases: ['router', 'aggregator', 'gateway', 'multi-model'],
  },
  {
    providerId: 'opencode-go',
    category: 'gateway',
    domain: 'opencode.ai',
    aliases: ['opencode', 'zen', 'go', 'gateway'],
  },
  {
    providerId: 'deepseek',
    category: 'cn',
    domain: 'api.deepseek.com',
    aliases: ['deepseek', 'r1', 'v3', 'v4'],
  },
  {
    providerId: 'qwen',
    category: 'cn',
    domain: 'dashscope.aliyuncs.com',
    aliases: ['qwen', 'tongyi', 'alibaba', 'aliyun', 'dashscope'],
  },
  {
    providerId: 'kimi',
    category: 'cn',
    domain: 'api.moonshot.ai',
    aliases: ['kimi', 'moonshot', 'k2'],
  },
  {
    providerId: 'zhipu',
    category: 'cn',
    domain: 'open.bigmodel.cn',
    aliases: ['zhipu', 'glm', 'chatglm', 'bigmodel'],
  },
  {
    providerId: 'doubao',
    category: 'cn',
    domain: 'ark.cn-beijing.volces.com',
    aliases: ['doubao', 'volcengine', 'volces', 'bytedance', 'ark', 'seed'],
  },
  {
    providerId: 'mimo',
    category: 'cn',
    domain: 'api.xiaomimimo.com',
    aliases: ['xiaomi', 'mimo'],
  },
  {
    providerId: 'ollama',
    category: 'local_custom',
    domain: 'localhost:11434',
    aliases: ['ollama', 'local', 'self-hosted', 'llama'],
    subtitleKey: 'ai.providers.modal.subtitle.ollama',
  },
  {
    providerId: 'custom',
    category: 'local_custom',
    domain: '',
    aliases: ['custom', 'openai-compatible', 'anthropic-compatible', 'proxy', 'relay', 'self-hosted'],
    nameKey: 'ai.providers.modal.customName',
    subtitleKey: 'ai.providers.modal.subtitle.custom',
  },
];

export const PROVIDER_CATALOG_BY_ID: Readonly<Record<AIProviderId, ProviderCatalogEntry>> =
  Object.fromEntries(PROVIDER_CATALOG.map((entry) => [entry.providerId, entry])) as Record<
    AIProviderId,
    ProviderCatalogEntry
  >;

export interface ProviderSearchableText {
  displayName: string;
  subtitle?: string;
  description?: string;
  categoryLabel?: string;
}

export function extractProviderDomain(baseURL: string | undefined): string {
  if (!baseURL) return '';
  try {
    const parsed = new URL(baseURL);
    return parsed.port ? `${parsed.hostname}:${parsed.port}` : parsed.hostname;
  } catch {
    return '';
  }
}

export function matchesProviderCatalogQuery(
  entry: ProviderCatalogEntry,
  query: string,
  presets: Readonly<Record<AIProviderId, ProviderPreset>>,
  extra?: ProviderSearchableText,
): boolean {
  const trimmed = query.trim().toLowerCase();
  if (!trimmed) return true;

  const preset = presets[entry.providerId];
  const haystack = [
    entry.providerId,
    preset?.name ?? '',
    entry.domain,
    ...entry.aliases,
    extra?.displayName ?? '',
    extra?.subtitle ?? '',
    extra?.description ?? '',
    extra?.categoryLabel ?? '',
  ]
    .join(' ')
    .toLowerCase();

  return trimmed.split(/\s+/).every((token) => token.length === 0 || haystack.includes(token));
}

export function filterProviderCatalog(
  entries: readonly ProviderCatalogEntry[],
  query: string,
  presets: Readonly<Record<AIProviderId, ProviderPreset>>,
  getExtra?: (entry: ProviderCatalogEntry) => ProviderSearchableText,
): ProviderCatalogEntry[] {
  if (!query.trim()) return [...entries];
  return entries.filter((entry) =>
    matchesProviderCatalogQuery(entry, query, presets, getExtra?.(entry)),
  );
}

export interface ProviderCatalogSection {
  category: ProviderCatalogCategory;
  entries: ProviderCatalogEntry[];
}

export function groupProviderCatalog(
  entries: readonly ProviderCatalogEntry[],
): ProviderCatalogSection[] {
  const sections: ProviderCatalogSection[] = [];
  for (const category of PROVIDER_CATALOG_CATEGORY_ORDER) {
    const matching = entries.filter((entry) => entry.category === category);
    if (matching.length > 0) {
      sections.push({ category, entries: matching });
    }
  }
  return sections;
}

export function countProviderCatalogByTab(
  entries: readonly ProviderCatalogEntry[],
): Record<ProviderPickerTab, number> {
  const counts: Record<ProviderPickerTab, number> = {
    all: entries.length,
    sponsor: 0,
    official: 0,
    gateway: 0,
    cn: 0,
    local_custom: 0,
  };
  for (const entry of entries) {
    counts[entry.category] += 1;
  }
  return counts;
}
