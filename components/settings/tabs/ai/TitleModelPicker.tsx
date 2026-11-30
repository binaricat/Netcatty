import React, { useEffect, useState } from "react";
import type { TitleModelConfig } from "../../../../domain/aiSessionTitle";
import { seedProviderModelCatalog } from "../../../../infrastructure/ai/cattyProviderModels";
import type { ProviderConfig } from "../../../../infrastructure/ai/types";
import { useProviderModelCatalog } from "../../../ai/useProviderModelCatalog";
import { Select } from "../../settings-ui";
import {
  buildTitleModelPickerViewModel,
  TITLE_MODEL_INHERIT_VALUE,
} from "./titleModelPickerViewModel";

export {
  buildTitleModelPickerViewModel,
  TITLE_MODEL_INHERIT_VALUE,
  type TitleModelPickerOption,
  type TitleModelPickerViewModel,
} from "./titleModelPickerViewModel";

export interface TitleModelPickerProps {
  providers: ProviderConfig[];
  activeProviderId: string;
  activeModelId: string;
  agentProviderMap: Record<string, string>;
  agentModelMap: Record<string, string>;
  value: TitleModelConfig | null;
  onChange: (config: TitleModelConfig | null) => void;
  t: (key: string) => string;
}

/** Provider + model pickers for the one-shot title model. */
export const TitleModelPicker: React.FC<TitleModelPickerProps> = ({
  providers,
  activeProviderId,
  activeModelId,
  agentProviderMap,
  agentModelMap,
  value,
  onChange,
  t,
}) => {
  // Hold a newly chosen provider locally until it has a concrete non-empty
  // modelId so incomplete configs are never persisted to storage.
  const [pendingProviderId, setPendingProviderId] = useState<string | null>(null);
  useEffect(() => {
    setPendingProviderId(null);
  }, [value]);

  const vm = buildTitleModelPickerViewModel({
    providers,
    activeProviderId,
    activeModelId,
    agentProviderMap,
    agentModelMap,
    value,
    pendingProviderId,
    t,
  });

  const catalog = useProviderModelCatalog(
    vm.selectedEnabledProvider,
    Boolean(vm.selectedEnabledProvider),
  );

  if (vm.mode === "none") {
    return (
      <span className="text-xs text-muted-foreground">
        {t("ai.chatHistory.titleModel.none")}
      </span>
    );
  }

  const baseModelOptions = catalog.models.map((model) => ({
    value: model.id,
    label: model.name || model.id,
  }));
  const modelOptions = vm.activeModelId
    && !baseModelOptions.some((option) => option.value === vm.activeModelId)
    ? [{ value: vm.activeModelId, label: vm.activeModelId }, ...baseModelOptions]
    : baseModelOptions;

  return (
    <div className="flex flex-wrap items-center justify-end gap-2">
      <Select
        value={vm.providerSelectValue}
        options={vm.providerOptions}
        onChange={(nextValue) => {
          if (nextValue === TITLE_MODEL_INHERIT_VALUE) {
            setPendingProviderId(null);
            onChange(null);
            return;
          }
          const provider = providers.find((item) => item.id === nextValue && Boolean(item.enabled));
          if (!provider) return;
          const fallbackModelId = (provider.defaultModel ?? "").trim()
            || seedProviderModelCatalog(provider).models[0]?.id
            || "";
          if (fallbackModelId) {
            setPendingProviderId(null);
            onChange({ providerId: provider.id, modelId: fallbackModelId });
          } else {
            setPendingProviderId(provider.id);
          }
        }}
        className="w-48"
        placeholder={t("ai.chatHistory.titleModel.providerPlaceholder")}
      />
      {vm.mode === "inherit" ? (
        vm.inheritedLabel ? (
          <span
            data-section="ai-title-model-inherited"
            className="text-xs text-muted-foreground max-w-48 truncate"
            title={vm.inheritedLabel}
          >
            {vm.inheritedLabel}
          </span>
        ) : null
      ) : (
        <Select
          value={vm.activeModelId}
          options={modelOptions}
          onChange={(modelId) => {
            if (!vm.selectedEnabledProvider || !modelId) return;
            setPendingProviderId(null);
            onChange({ providerId: vm.selectedEnabledProvider.id, modelId });
          }}
          className="w-48"
          disabled={!vm.selectedEnabledProvider || (catalog.loading && !catalog.fetched)}
          placeholder={t("ai.chatHistory.titleModel.modelPlaceholder")}
        />
      )}
    </div>
  );
};
