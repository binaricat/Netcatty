import type { DiscoveredAgent, ExternalAgentConfig } from './types';
import { getCommandBasename, isPathLikeCommand } from './shared/pathLikeCommand';

export { isPathLikeCommand, getCommandBasename };

export type ManagedAgentKey = 'codex' | 'claude' | 'copilot' | 'agy' | 'cursor' | 'opencode' | 'grok' | 'codebuddy' | 'mimo';

const MANAGED_AGENT_META: Record<ManagedAgentKey, { commandNames: string[]; sdkBackend: string }> = {
  codex: { commandNames: ['codex'], sdkBackend: 'codex' },
  claude: { commandNames: ['claude'], sdkBackend: 'claude' },
  copilot: { commandNames: ['copilot'], sdkBackend: 'copilot' },
  agy: { commandNames: ['agy'], sdkBackend: 'agy' },
  cursor: { commandNames: ['cursor'], sdkBackend: 'cursor' },
  opencode: { commandNames: ['opencode'], sdkBackend: 'opencode' },
  grok: { commandNames: ['grok'], sdkBackend: 'grok' },
  codebuddy: { commandNames: ['codebuddy'], sdkBackend: 'codebuddy' },
  mimo: { commandNames: ['mimo'], sdkBackend: 'mimo' },
};

export function isSettingsManagedDiscoveredAgent(
  agent: Pick<DiscoveredAgent, 'command'>,
): agent is Pick<DiscoveredAgent, 'command'> & { command: ManagedAgentKey } {
  return agent.command === 'codex'
    || agent.command === 'claude'
    || agent.command === 'copilot'
    || agent.command === 'agy'
    || agent.command === 'cursor'
    || agent.command === 'codebuddy'
    || agent.command === 'opencode'
    || agent.command === 'grok'
    || agent.command === 'mimo';
}

export function matchesManagedAgentConfig(
  agent: Pick<ExternalAgentConfig, 'id' | 'command' | 'sdkBackend' | 'acpCommand'>,
  agentKey: ManagedAgentKey,
): boolean {
  const meta = MANAGED_AGENT_META[agentKey];
  const basename = getCommandBasename(agent.command);
  if (agentKey === 'claude') {
    return (
      agent.id === 'discovered_claude' ||
      basename === 'claude' ||
      basename.startsWith('claude.')
    );
  }
  return (
    agent.id === `discovered_${agentKey}` ||
    getExternalAgentSdkBackend(agent) === meta.sdkBackend ||
    meta.commandNames.some((commandName) => basename === commandName || basename.startsWith(`${commandName}.`))
  );
}

export function getExternalAgentSdkBackend(
  agent: Pick<ExternalAgentConfig, 'sdkBackend' | 'acpCommand'> | undefined,
): string | undefined {
  return agent?.sdkBackend || agent?.acpCommand || undefined;
}

export function getManualAgentCommand(
  config: Pick<ExternalAgentConfig, 'command' | 'commandSource'> | null | undefined,
): string | undefined {
  const command = String(config?.command || '').trim();
  return config?.commandSource === 'manual' && command ? command : undefined;
}
