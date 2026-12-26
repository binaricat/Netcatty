import { useEffect, useMemo, useState } from 'react';
import { getNetcattyBridge } from '../../infrastructure/ai/aiChatStreamingSupport';
import { getManualAgentCommand, matchesManagedAgentConfig } from '../../infrastructure/ai/managedAgents';
import type { ExternalAgentConfig } from '../../infrastructure/ai/types';

export interface CodexConfigModelInfo {
  model: string | null;
  catalogModels: string[];
}

const EMPTY_CODEX_CONFIG_MODEL_INFO: CodexConfigModelInfo = {
  model: null,
  catalogModels: [],
};

/** Share the config probe between the picker and sends, scoped to this agent. */
export function useCodexConfigModel(agent: ExternalAgentConfig | undefined, isVisible: boolean) {
  const { loadConfig, loadModel } = useMemo(() => {
    let pending: Promise<CodexConfigModelInfo> | undefined;
    const loadConfig = () => {
      pending ??= Promise.resolve().then(async (): Promise<CodexConfigModelInfo> => {
        if (!isVisible || !agent || !matchesManagedAgentConfig(agent, 'codex')) {
          return EMPTY_CODEX_CONFIG_MODEL_INFO;
        }
        const info = await getNetcattyBridge()?.aiCodexGetIntegration?.({
          codexPath: getManualAgentCommand(agent),
          agentEnv: agent.env,
        }) as { customConfig?: { model?: string | null; modelCatalogModels?: string[] } | null } | undefined;
        const model = info?.customConfig?.model || null;
        const rawCatalog = info?.customConfig?.modelCatalogModels;
        const catalogModels = Array.isArray(rawCatalog)
          ? rawCatalog.filter((slug): slug is string => typeof slug === 'string' && slug.length > 0)
          : [];
        return { model, catalogModels };
      }).catch(() => EMPTY_CODEX_CONFIG_MODEL_INFO);
      return pending;
    };
    const loadModel = () => loadConfig().then((info) => info.model);
    return { loadConfig, loadModel };
  // Reopening the panel refreshes config changed outside Netcatty.
  }, [agent, isVisible]);
  const [result, setResult] = useState<{ loadConfig: typeof loadConfig; info: CodexConfigModelInfo }>();
  useEffect(() => {
    if (!isVisible) return;
    let cancelled = false;
    void loadConfig().then(info => {
      if (!cancelled) setResult({ loadConfig, info });
    });
    return () => { cancelled = true; };
  }, [isVisible, loadConfig]);
  const resolved = result?.loadConfig === loadConfig ? result.info : EMPTY_CODEX_CONFIG_MODEL_INFO;
  return {
    model: resolved.model,
    catalogModels: resolved.catalogModels,
    loadModel,
    loadConfig,
    // `model` is null both while the probe is pending and when no locked model
    // exists; this flag lets consumers distinguish the unresolved state.
    isPending: result?.loadConfig !== loadConfig,
  };
}
