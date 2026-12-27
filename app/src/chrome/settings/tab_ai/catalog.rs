use super::*;
use netcatty_ui::i18n::Messages;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiProviderId {
    Hualong,
    Zhenapi,
    Marucode,
    OpenAi,
    Anthropic,
    Google,
    Ollama,
    OpenRouter,
    OpencodeGo,
    Qwen,
    DeepSeek,
    Kimi,
    Zhipu,
    Doubao,
    Mimo,
    Custom,
}

impl AiProviderId {
    pub const ALL: &'static [Self] = &[
        Self::Hualong,
        Self::Zhenapi,
        Self::Marucode,
        Self::OpenAi,
        Self::Anthropic,
        Self::Google,
        Self::OpenRouter,
        Self::OpencodeGo,
        Self::DeepSeek,
        Self::Qwen,
        Self::Kimi,
        Self::Zhipu,
        Self::Doubao,
        Self::Mimo,
        Self::Ollama,
        Self::Custom,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hualong => "hualong",
            Self::Zhenapi => "zhenapi",
            Self::Marucode => "marucode",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Google => "google",
            Self::Ollama => "ollama",
            Self::OpenRouter => "openrouter",
            Self::OpencodeGo => "opencode-go",
            Self::Qwen => "qwen",
            Self::DeepSeek => "deepseek",
            Self::Kimi => "kimi",
            Self::Zhipu => "zhipu",
            Self::Doubao => "doubao",
            Self::Mimo => "mimo",
            Self::Custom => "custom",
        }
    }

    pub fn from_wire(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hualong" => Self::Hualong,
            "zhenapi" => Self::Zhenapi,
            "marucode" => Self::Marucode,
            "openai" => Self::OpenAi,
            "anthropic" => Self::Anthropic,
            "google" | "google gemini" | "gemini" => Self::Google,
            "ollama" | "ollama (local)" => Self::Ollama,
            "openrouter" => Self::OpenRouter,
            "opencode-go" => Self::OpencodeGo,
            "qwen" => Self::Qwen,
            "deepseek" => Self::DeepSeek,
            "kimi" => Self::Kimi,
            "zhipu" => Self::Zhipu,
            "doubao" => Self::Doubao,
            "mimo" => Self::Mimo,
            _ => Self::Custom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderStyle {
    OpenAi,
    Anthropic,
    Google,
}

impl ProviderStyle {
    pub const ALL: &'static [Self] = &[Self::Anthropic, Self::OpenAi, Self::Google];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Google => "google",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Google => "Google",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai" => Some(Self::OpenAi),
            "anthropic" => Some(Self::Anthropic),
            "google" => Some(Self::Google),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpenAiApiFormat {
    Chat,
    Responses,
}

impl OpenAiApiFormat {
    pub const ALL: &'static [Self] = &[Self::Chat, Self::Responses];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Responses => "responses",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Chat => "Chat Completions",
            Self::Responses => "Responses API",
        }
    }

    pub fn from_wire(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("responses") {
            Self::Responses
        } else {
            Self::Chat
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixedModelProtocol {
    Chat,
    Responses,
    Messages,
    Google,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderCatalogCategory {
    Sponsor,
    Official,
    Gateway,
    Cn,
    LocalCustom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderPickerTab {
    All,
    Sponsor,
    Official,
    Gateway,
    Cn,
    LocalCustom,
}

pub const PROVIDER_CATALOG_CATEGORY_ORDER: &[ProviderCatalogCategory] = &[
    ProviderCatalogCategory::Sponsor,
    ProviderCatalogCategory::Official,
    ProviderCatalogCategory::Gateway,
    ProviderCatalogCategory::Cn,
    ProviderCatalogCategory::LocalCustom,
];

pub const PROVIDER_PICKER_TABS: &[ProviderPickerTab] = &[
    ProviderPickerTab::All,
    ProviderPickerTab::Sponsor,
    ProviderPickerTab::Official,
    ProviderPickerTab::Gateway,
    ProviderPickerTab::Cn,
    ProviderPickerTab::LocalCustom,
];

impl ProviderCatalogCategory {
    pub const fn as_tab(self) -> ProviderPickerTab {
        match self {
            Self::Sponsor => ProviderPickerTab::Sponsor,
            Self::Official => ProviderPickerTab::Official,
            Self::Gateway => ProviderPickerTab::Gateway,
            Self::Cn => ProviderPickerTab::Cn,
            Self::LocalCustom => ProviderPickerTab::LocalCustom,
        }
    }
}

impl ProviderPickerTab {
    pub fn label(self, messages: Messages) -> &'static str {
        messages.text(match self {
            Self::All => "ai.providers.modal.category.all",
            Self::Sponsor => "ai.providers.modal.category.sponsor",
            Self::Official => "ai.providers.modal.category.official",
            Self::Gateway => "ai.providers.modal.category.gateway",
            Self::Cn => "ai.providers.modal.category.cn",
            Self::LocalCustom => "ai.providers.modal.category.localCustom",
        })
    }

    pub const fn category(self) -> Option<ProviderCatalogCategory> {
        match self {
            Self::All => None,
            Self::Sponsor => Some(ProviderCatalogCategory::Sponsor),
            Self::Official => Some(ProviderCatalogCategory::Official),
            Self::Gateway => Some(ProviderCatalogCategory::Gateway),
            Self::Cn => Some(ProviderCatalogCategory::Cn),
            Self::LocalCustom => Some(ProviderCatalogCategory::LocalCustom),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub provider_id: AiProviderId,
    pub name: &'static str,
    pub default_base_url: &'static str,
    pub models_endpoint: Option<&'static str>,
    pub default_models: &'static [&'static str],
    pub sponsor_url: Option<&'static str>,
    pub fixed_protocol: bool,
    pub model_protocols: &'static [(&'static str, FixedModelProtocol)],
}

pub(super) const OPENCODE_GO_MODEL_PROTOCOLS: &[(&str, FixedModelProtocol)] = &[
    ("grok-4.7", FixedModelProtocol::Responses),
    ("gpt-5.6-luna", FixedModelProtocol::Responses),
    ("gpt-6-luna", FixedModelProtocol::Responses),
    ("muse-spark-1.2-contributor", FixedModelProtocol::Responses),
    ("muse-spark-1.3-contributor", FixedModelProtocol::Responses),
    ("claude-haiku-5-5", FixedModelProtocol::Messages),
    ("minimax-m3", FixedModelProtocol::Messages),
    ("qwen3.8-max", FixedModelProtocol::Messages),
    ("qwen3.8-flash", FixedModelProtocol::Messages),
    ("qwen3.7-plus", FixedModelProtocol::Messages),
    ("qwen4-max", FixedModelProtocol::Messages),
    ("gemini-4-argon", FixedModelProtocol::Google),
];

pub(super) const OPENCODE_GO_DEFAULT_MODELS: &[&str] = &[
    "deepseek-v4.1-flash",
    "deepseek-v4-pro",
    "glm-5.3",
    "glm-5.3-flash",
    "glm-5.2",
    "kimi-k3",
    "kimi-k3.1-pro",
    "kimi-k2.7-code",
    "qwen4-max",
    "qwen3.8-max",
    "qwen3.8-flash",
    "qwen3.7-plus",
    "minimax-m3",
    "minimax-m3.1-flash",
    "mimo-v2.6-pro",
    "mimo-v2.6-flash",
    "grok-4.7",
    "gpt-5.6-luna",
    "gpt-6-luna",
    "claude-haiku-5-5",
    "gemini-4-argon",
    "longcat-2.0",
    "step-5-preview",
    "hy4",
    "hy3",
    "beam-free",
    "iceman-contributor-free",
    "longcat-2.5-free",
    "hy4-flash-free",
];

pub(super) const QWEN_DEFAULT_MODELS: &[&str] = &[
    "qwen3.7-plus",
    "qwen3.7-max",
    "qwen3.6-plus",
    "qwen3.6-flash",
    "qwen3.6-max-preview",
    "qwen3.5-plus",
    "qwen3-coder-plus",
    "qwen3-coder-flash",
    "qwen-plus",
    "qwen-plus-latest",
];

pub(super) const DEEPSEEK_DEFAULT_MODELS: &[&str] = &[
    "deepseek-v4-flash",
    "deepseek-v4-pro",
    "deepseek-chat",
    "deepseek-reasoner",
];

pub(super) const KIMI_DEFAULT_MODELS: &[&str] = &[
    "kimi-k2.6",
    "kimi-k2.5",
    "moonshot-v1-128k",
    "moonshot-v1-32k",
    "moonshot-v1-8k",
];

pub(super) const ZHIPU_DEFAULT_MODELS: &[&str] = &[
    "glm-5.1",
    "glm-5",
    "glm-5-turbo",
    "glm-4.7",
    "glm-4.7-flash",
    "glm-4.6",
    "glm-4.5",
    "glm-4.5-air",
];

pub(super) const DOUBAO_DEFAULT_MODELS: &[&str] = &[
    "doubao-seed-2-0-pro-260215",
    "doubao-seed-2-0-lite-260215",
    "doubao-seed-2-0-mini-260215",
    "doubao-seed-2-0-code-preview-260215",
];

pub(super) const MIMO_DEFAULT_MODELS: &[&str] = &["mimo-v2.5-pro", "mimo-v2.5"];

pub(super) const HUALONG_DEFAULT_MODELS: &[&str] = &["deepseek-v4.1-flash"];

pub const OPENCODE_GO_DEFAULT_MODEL: &str = "kimi-k2.7-code";

pub fn provider_preset(id: AiProviderId) -> ProviderPreset {
    match id {
        AiProviderId::Hualong => ProviderPreset {
            provider_id: AiProviderId::Hualong,
            name: "HuaLongAI",
            default_base_url: "https://api.hualong.online/v1",
            models_endpoint: Some("/models"),
            default_models: HUALONG_DEFAULT_MODELS,
            sponsor_url: Some("https://netcatty.hualong-ai.com/"),
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Zhenapi => ProviderPreset {
            provider_id: AiProviderId::Zhenapi,
            name: "ZhenAPI",
            default_base_url: "https://api.zhenapi.ai/v1",
            models_endpoint: Some("/models"),
            default_models: &["gpt-6.2-sol", "claude-sonnet-5-5", "deepseek-flash"],
            sponsor_url: Some("https://zhenapi.ai/p/netcatty"),
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Marucode => ProviderPreset {
            provider_id: AiProviderId::Marucode,
            name: "MaruCode",
            default_base_url: "https://api.muteki.site/v1",
            models_endpoint: Some("/models"),
            default_models: &["gpt-6.3-astra-sol", "claude-fable-5-2", "claude-opus-5-5"],
            sponsor_url: Some("https://api.muteki.site/register?aff=NETCATTY"),
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::OpenAi => ProviderPreset {
            provider_id: AiProviderId::OpenAi,
            name: "OpenAI",
            default_base_url: "https://api.openai.com/v1",
            models_endpoint: Some("/models"),
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Anthropic => ProviderPreset {
            provider_id: AiProviderId::Anthropic,
            name: "Anthropic",
            default_base_url: "https://api.anthropic.com",
            models_endpoint: Some("/v1/models"),
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Google => ProviderPreset {
            provider_id: AiProviderId::Google,
            name: "Google AI",
            default_base_url: "https://generativelanguage.googleapis.com/v1beta",
            models_endpoint: None,
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Ollama => ProviderPreset {
            provider_id: AiProviderId::Ollama,
            name: "Ollama",
            default_base_url: "http://localhost:11434/v1",
            models_endpoint: Some("/models"),
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::OpenRouter => ProviderPreset {
            provider_id: AiProviderId::OpenRouter,
            name: "OpenRouter",
            default_base_url: "https://openrouter.ai/api/v1",
            models_endpoint: Some("/models"),
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::OpencodeGo => ProviderPreset {
            provider_id: AiProviderId::OpencodeGo,
            name: "OpenCode Go",
            default_base_url: "https://opencode.ai/inference/go/openai/v1",
            models_endpoint: Some("/models"),
            default_models: OPENCODE_GO_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: true,
            model_protocols: OPENCODE_GO_MODEL_PROTOCOLS,
        },
        AiProviderId::Qwen => ProviderPreset {
            provider_id: AiProviderId::Qwen,
            name: "Qwen",
            default_base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            models_endpoint: Some("/models"),
            default_models: QWEN_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::DeepSeek => ProviderPreset {
            provider_id: AiProviderId::DeepSeek,
            name: "DeepSeek",
            default_base_url: "https://api.deepseek.com/v1",
            models_endpoint: Some("/models"),
            default_models: DEEPSEEK_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Kimi => ProviderPreset {
            provider_id: AiProviderId::Kimi,
            name: "Kimi",
            default_base_url: "https://api.moonshot.ai/v1",
            models_endpoint: Some("/models"),
            default_models: KIMI_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Zhipu => ProviderPreset {
            provider_id: AiProviderId::Zhipu,
            name: "Zhipu",
            default_base_url: "https://open.bigmodel.cn/api/paas/v4",
            models_endpoint: Some("/models"),
            default_models: ZHIPU_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Doubao => ProviderPreset {
            provider_id: AiProviderId::Doubao,
            name: "Doubao",
            default_base_url: "https://ark.cn-beijing.volces.com/api/v3",
            models_endpoint: Some("/models"),
            default_models: DOUBAO_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Mimo => ProviderPreset {
            provider_id: AiProviderId::Mimo,
            name: "Xiaomi MiMo",
            default_base_url: "https://api.xiaomimimo.com/v1",
            models_endpoint: Some("/models"),
            default_models: MIMO_DEFAULT_MODELS,
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
        AiProviderId::Custom => ProviderPreset {
            provider_id: AiProviderId::Custom,
            name: "Custom",
            default_base_url: "",
            models_endpoint: None,
            default_models: &[],
            sponsor_url: None,
            fixed_protocol: false,
            model_protocols: &[],
        },
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderCatalogEntry {
    pub provider_id: AiProviderId,
    pub category: ProviderCatalogCategory,
    pub domain: &'static str,
    pub aliases: &'static [&'static str],
    pub display_name: Option<&'static str>,
    pub subtitle: Option<&'static str>,
    pub is_sponsor: bool,
    pub sponsor_url: Option<&'static str>,
    pub sponsor_badge: Option<&'static str>,
    pub sponsor_description: Option<&'static str>,
    pub sponsor_cta: Option<&'static str>,
}

pub const PROVIDER_CATALOG: &[ProviderCatalogEntry] = &[
    ProviderCatalogEntry {
        provider_id: AiProviderId::Hualong,
        category: ProviderCatalogCategory::Sponsor,
        domain: "api.hualong.online",
        aliases: &[
            "hualong",
            "hualongai",
            "hualong-ai",
            "codex",
            "claude",
            "deepseek",
            "relay",
            "sponsor",
            "partner",
            "openai",
        ],
        display_name: Some("HuaLongAI"),
        subtitle: Some("Codex, DeepSeek & Claude relay with SLA > 99.2%"),
        is_sponsor: true,
        sponsor_url: Some("https://netcatty.hualong-ai.com/"),
        sponsor_badge: Some("Partner"),
        sponsor_description: Some(
            "Official Netcatty partner relay with multi-model access (Codex, DeepSeek, Claude) and high-availability routing.",
        ),
        sponsor_cta: Some("Get API Key"),
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Zhenapi,
        category: ProviderCatalogCategory::Sponsor,
        domain: "api.zhenapi.ai",
        aliases: &["zhenapi", "zhen-api", "claude", "codex", "gpt", "gemini", "grok", "deepseek", "glm", "relay", "gateway", "sponsor", "partner", "openai"],
        display_name: Some("ZhenAPI"),
        subtitle: Some("Claude · Codex · Gemini · DeepSeek"),
        is_sponsor: true,
        sponsor_url: Some("https://zhenapi.ai/p/netcatty"),
        sponsor_badge: Some("¥5 Free"),
        sponsor_description: Some("Enterprise-grade AI API gateway for official Claude, Codex/GPT, Gemini, Grok, and DeepSeek models. Side-by-side official rate comparison, zero prompt logging, ¥0 charge on errors, non-expiring balance, and corporate invoicing."),
        sponsor_cta: Some("Claim ¥5 Credit"),
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Marucode,
        category: ProviderCatalogCategory::Sponsor,
        domain: "api.muteki.site",
        aliases: &["marucode", "maru", "muteki", "claude", "codex", "gpt", "websocket", "relay", "gateway", "sponsor", "partner", "openai"],
        display_name: Some("MaruCode"),
        subtitle: Some("Codex · Claude · WebSocket"),
        is_sponsor: true,
        sponsor_url: Some("https://api.muteki.site/register?aff=NETCATTY"),
        sponsor_badge: Some("Codex 0.045x"),
        sponsor_description: Some("Self-managed API relay offering Codex (GPT 6.3 Astra Sol), Claude (Fable 5.2, Opus 5.5), and GPT Image 2.6 with WebSocket support, transparent pricing (Codex 0.045x, Claude 0.25x), real-time exchange rates, and model fingerprint detection."),
        sponsor_cta: Some("Register"),
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::OpenAi,
        category: ProviderCatalogCategory::Official,
        domain: "api.openai.com",
        aliases: &["gpt", "chatgpt", "o1", "o3", "o4", "codex", "responses"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Anthropic,
        category: ProviderCatalogCategory::Official,
        domain: "api.anthropic.com",
        aliases: &["claude", "opus", "sonnet", "haiku"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Google,
        category: ProviderCatalogCategory::Official,
        domain: "generativelanguage.googleapis.com",
        aliases: &["gemini", "google ai", "aistudio", "vertex"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::OpenRouter,
        category: ProviderCatalogCategory::Gateway,
        domain: "openrouter.ai",
        aliases: &["router", "aggregator", "gateway", "multi-model"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::OpencodeGo,
        category: ProviderCatalogCategory::Gateway,
        domain: "opencode.ai",
        aliases: &["opencode", "zen", "go", "gateway"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::DeepSeek,
        category: ProviderCatalogCategory::Cn,
        domain: "api.deepseek.com",
        aliases: &["deepseek", "r1", "v3", "v4"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Qwen,
        category: ProviderCatalogCategory::Cn,
        domain: "dashscope.aliyuncs.com",
        aliases: &["qwen", "tongyi", "alibaba", "aliyun", "dashscope"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Kimi,
        category: ProviderCatalogCategory::Cn,
        domain: "api.moonshot.ai",
        aliases: &["kimi", "moonshot", "k2"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Zhipu,
        category: ProviderCatalogCategory::Cn,
        domain: "open.bigmodel.cn",
        aliases: &["zhipu", "glm", "chatglm", "bigmodel"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Doubao,
        category: ProviderCatalogCategory::Cn,
        domain: "ark.cn-beijing.volces.com",
        aliases: &["doubao", "volcengine", "volces", "bytedance", "ark", "seed"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Mimo,
        category: ProviderCatalogCategory::Cn,
        domain: "api.xiaomimimo.com",
        aliases: &["xiaomi", "mimo"],
        display_name: None,
        subtitle: None,
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Ollama,
        category: ProviderCatalogCategory::LocalCustom,
        domain: "localhost:11434",
        aliases: &["ollama", "local", "self-hosted", "llama"],
        display_name: None,
        subtitle: Some("Local models via localhost:11434"),
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
    ProviderCatalogEntry {
        provider_id: AiProviderId::Custom,
        category: ProviderCatalogCategory::LocalCustom,
        domain: "",
        aliases: &[
            "custom",
            "openai-compatible",
            "anthropic-compatible",
            "proxy",
            "relay",
            "self-hosted",
        ],
        display_name: Some("Custom Provider"),
        subtitle: Some("Any OpenAI, Anthropic, or Google-compatible endpoint"),
        is_sponsor: false,
        sponsor_url: None,
        sponsor_badge: None,
        sponsor_description: None,
        sponsor_cta: None,
    },
];

impl ProviderCatalogEntry {
    pub fn sponsor_text(&self, messages: Messages, suffix: &str) -> Option<&'static str> {
        if !self.is_sponsor { return None; }
        messages.lookup(&format!("ai.providers.sponsor.{}.{suffix}", self.provider_id.as_str()))
    }

    pub fn name(&self, messages: Messages) -> &'static str {
        if self.provider_id == AiProviderId::Custom {
            return messages.text("ai.providers.modal.customName");
        }
        self.sponsor_text(messages, "name").or(self.display_name)
            .unwrap_or_else(|| provider_preset(self.provider_id).name)
    }

    pub fn subtitle(&self, messages: Messages) -> &'static str {
        match self.provider_id {
            AiProviderId::Custom => messages.text("ai.providers.modal.subtitle.custom"),
            AiProviderId::Ollama => messages.text("ai.providers.modal.subtitle.ollama"),
            _ => self.sponsor_text(messages, "tagline").or(self.subtitle).unwrap_or(self.domain),
        }
    }
}

/// Port of `domain/aiProviderCatalog.ts:extractProviderDomain`.
pub fn extract_provider_domain(base_url: Option<&str>) -> String {
    let Some(raw) = base_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let rest = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or("");
    if rest.is_empty() {
        return String::new();
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.is_empty() {
        return String::new();
    }
    host_port.to_string()
}

/// Port of `domain/aiProviderCatalog.ts:matchesProviderCatalogQuery`.
pub fn filter_provider_catalog(query: &str, messages: Messages) -> Vec<&'static ProviderCatalogEntry> {
    let normalized = query.to_lowercase();
    let terms: Vec<_> = normalized.split_whitespace().collect();
    if terms.is_empty() {
        return PROVIDER_CATALOG.iter().collect();
    }
    PROVIDER_CATALOG.iter().filter(|entry| {
        let mut parts = vec![
            entry.provider_id.as_str(),
            provider_preset(entry.provider_id).name,
            entry.domain,
            entry.name(messages),
            entry.subtitle(messages),
            entry.category.as_tab().label(messages),
        ];
        parts.extend(entry.aliases.iter().copied());
        parts.extend(entry.sponsor_text(messages, "description").or(entry.sponsor_description));
        let haystack = parts.join(" ").to_lowercase();
        terms.iter().all(|term| haystack.contains(term))
    }).collect()
}

pub struct ProviderCatalogSection {
    pub category: ProviderCatalogCategory,
    pub entries: Vec<&'static ProviderCatalogEntry>,
}

pub fn group_provider_catalog(
    entries: &[&'static ProviderCatalogEntry],
) -> Vec<ProviderCatalogSection> {
    let mut sections = Vec::new();
    for &category in PROVIDER_CATALOG_CATEGORY_ORDER {
        let matching: Vec<&'static ProviderCatalogEntry> = entries
            .iter()
            .copied()
            .filter(|e| e.category == category)
            .collect();
        if !matching.is_empty() {
            sections.push(ProviderCatalogSection {
                category,
                entries: matching,
            });
        }
    }
    sections
}

pub fn count_provider_catalog_by_tab(
    entries: &[&'static ProviderCatalogEntry],
) -> HashMap<ProviderPickerTab, usize> {
    let mut counts = HashMap::new();
    counts.insert(ProviderPickerTab::All, entries.len());
    for &cat in PROVIDER_CATALOG_CATEGORY_ORDER {
        counts.insert(cat.as_tab(), 0);
    }
    for entry in entries {
        *counts.entry(entry.category.as_tab()).or_insert(0) += 1;
    }
    counts
}

// Built-in provider icon catalog (19 entries from `components/settings/tabs/ai/types.ts:353-373`)
#[derive(Debug, Clone, Copy)]
pub struct BuiltinProviderIcon {
    pub id: &'static str,
    pub label: &'static str,
    pub name: &'static str,
    pub path: &'static str,
    pub bg_rgb: u32,
}

pub const BUILTIN_PROVIDER_ICONS: &[BuiltinProviderIcon] = &[
    BuiltinProviderIcon { id: "hualong", label: "HuaLongAI", name: "HuaLongAI", path: "ai/providers/hualong-ai.png", bg_rgb: 0xFFFFFF },
    BuiltinProviderIcon { id: "zhenapi", label: "ZhenAPI", name: "ZhenAPI", path: "ai/providers/zhenapi.svg", bg_rgb: 0x0E100B },
    BuiltinProviderIcon { id: "marucode", label: "MaruCode", name: "MaruCode", path: "ai/providers/marucode.png", bg_rgb: 0xFFF9EC },
    BuiltinProviderIcon { id: "anthropic", label: "Anthropic", name: "Anthropic", path: "ai/providers/anthropic.svg", bg_rgb: 0xEA580C },
    BuiltinProviderIcon { id: "openai", label: "OpenAI", name: "OpenAI", path: "ai/providers/openai.svg", bg_rgb: 0x059669 },
    BuiltinProviderIcon { id: "google", label: "Google", name: "Google", path: "ai/providers/google.svg", bg_rgb: 0x2563EB },
    BuiltinProviderIcon { id: "ollama", label: "Ollama", name: "Ollama", path: "ai/providers/ollama.svg", bg_rgb: 0x9333EA },
    BuiltinProviderIcon { id: "openrouter", label: "OpenRouter", name: "OpenRouter", path: "ai/providers/openrouter.svg", bg_rgb: 0xDB2777 },
    BuiltinProviderIcon { id: "deepseek", label: "DeepSeek", name: "DeepSeek", path: "ai/providers/deepseek.svg", bg_rgb: 0x4D6BFE },
    BuiltinProviderIcon { id: "moonshot", label: "Moonshot", name: "Moonshot", path: "ai/providers/moonshot.svg", bg_rgb: 0x27272A },
    BuiltinProviderIcon { id: "kimi", label: "Kimi", name: "Kimi", path: "ai/providers/kimi.svg", bg_rgb: 0x27272A },
    BuiltinProviderIcon { id: "qwen", label: "Qwen", name: "Qwen", path: "ai/providers/qwen.svg", bg_rgb: 0x615CED },
    BuiltinProviderIcon { id: "zhipu", label: "Zhipu", name: "Zhipu", path: "ai/providers/zhipu.svg", bg_rgb: 0x3859FF },
    BuiltinProviderIcon { id: "doubao", label: "Doubao", name: "Doubao", path: "ai/providers/doubao.svg", bg_rgb: 0x0066FF },
    BuiltinProviderIcon { id: "xiaomi", label: "Xiaomi", name: "Xiaomi MiMo", path: "ai/providers/xiaomi.svg", bg_rgb: 0xFF6900 },
    BuiltinProviderIcon { id: "mistral", label: "Mistral", name: "Mistral", path: "ai/providers/mistral.svg", bg_rgb: 0xFA520F },
    BuiltinProviderIcon { id: "cohere", label: "Cohere", name: "Cohere", path: "ai/providers/cohere.svg", bg_rgb: 0x39594D },
    BuiltinProviderIcon { id: "grok", label: "Grok / xAI", name: "Grok", path: "ai/providers/grok.svg", bg_rgb: 0x18181B },
    BuiltinProviderIcon { id: "perplexity", label: "Perplexity", name: "Perplexity", path: "ai/providers/perplexity.svg", bg_rgb: 0x1F8A8C },
    BuiltinProviderIcon { id: "groq", label: "Groq", name: "Groq", path: "ai/providers/groq.svg", bg_rgb: 0xF55036 },
    BuiltinProviderIcon { id: "huggingface", label: "Hugging Face", name: "Hugging Face", path: "ai/providers/huggingface.svg", bg_rgb: 0xFF9D00 },
];

pub fn find_builtin_provider_icon(id: &str) -> Option<&'static BuiltinProviderIcon> {
    BUILTIN_PROVIDER_ICONS.iter().find(|icon| icon.id == id)
}

pub const PROVIDER_REASONING_EFFORT_OPTIONS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub fn is_provider_reasoning_effort(val: Option<&str>) -> bool {
    val.is_some_and(|v| PROVIDER_REASONING_EFFORT_OPTIONS.contains(&v))
}

pub fn reasoning_effort_label(level: &str) -> &'static str {
    match level {
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "xhigh" => "xhigh (extra high)",
        "max" => "max",
        _ => "Default",
    }
}

