import { resolveCattyEffectiveModel, type TitleModelConfig } from "../../../../domain/aiSessionTitle";
import type { ProviderConfig } from "../../../../infrastructure/ai/types";

export const TITLE_MODEL_INHERIT_VALUE = "__netcatty_inherit_catty__";

export interface TitleModelPickerOption {
  value: string;
  label: string;
  disabled?: boolean;
}

export interface TitleModelPickerViewModel {
  mode: "none" | "inherit" | "explicit";
  providerSelectValue: string;
  providerOptions: TitleModelPickerOption[];
  selectedEnabledProvider: ProviderConfig | undefined;
  activeModelId: string;
  inheritedLabel: string | null;
}

/** Pure derivation for TitleModelPicker options and inherited summary. */
export function buildTitleModelPickerViewModel(input: {
  providers: readonly ProviderConfig[];
  activeProviderId: string;
  activeModelId: string;
  agentProviderMap: Readonly<Record<string, string>>;
  agentModelMap: Readonly<Record<string, string>>;
  value: TitleModelConfig | null;
  pendingProviderId?: string | null;
  t: (key: string) => string;
}): TitleModelPickerViewModel {
  const {
    providers,
    activeProviderId,
    activeModelId,
    agentProviderMap,
    agentModelMap,
    value,
    pendingProviderId = null,
    t,
  } = input;

  const enabledProviders = providers.filter((provider) => Boolean(provider.enabled));
  const inherited = resolveCattyEffectiveModel({
    providers,
    activeProviderId,
    activeModelId,
    agentProviderMap,
    agentModelMap,
  });
  const inheritedIsUsable = Boolean(
    inherited.provider && inherited.provider.enabled && inherited.modelId,
  );
  const inheritedLabel = inheritedIsUsable && inherited.provider
    ? `${inherited.provider.name} · ${inherited.modelId}`
    : null;

  const targetProviderId = pendingProviderId ?? value?.providerId ?? null;
  if (!targetProviderId && enabledProviders.length === 0) {
    return {
      mode: "none",
      providerSelectValue: TITLE_MODEL_INHERIT_VALUE,
      providerOptions: [],
      selectedEnabledProvider: undefined,
      activeModelId: "",
      inheritedLabel: null,
    };
  }

  const providerOptions: TitleModelPickerOption[] = [
    {
      value: TITLE_MODEL_INHERIT_VALUE,
      label: t("ai.chatHistory.titleModel.useCurrentCatty"),
    },
    ...enabledProviders.map((provider) => ({
      value: provider.id,
      label: provider.name,
    })),
  ];

  if (!targetProviderId) {
    return {
      mode: "inherit",
      providerSelectValue: TITLE_MODEL_INHERIT_VALUE,
      providerOptions,
      selectedEnabledProvider: undefined,
      activeModelId: "",
      inheritedLabel,
    };
  }

  const selectedEnabledProvider = enabledProviders.find((provider) => provider.id === targetProviderId);
  if (!selectedEnabledProvider) {
    const savedProvider = providers.find((provider) => provider.id === targetProviderId);
    providerOptions.push({
      value: targetProviderId,
      label: `${savedProvider?.name ?? targetProviderId} (${t("ai.chatHistory.titleModel.unavailable")})`,
      disabled: true,
    });
  }

  const resolvedModelId = pendingProviderId
    ? ""
    : (value?.modelId?.trim() || "");

  return {
    mode: "explicit",
    providerSelectValue: targetProviderId,
    providerOptions,
    selectedEnabledProvider,
    activeModelId: resolvedModelId,
    inheritedLabel,
  };
}
