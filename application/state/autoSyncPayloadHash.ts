import { toPersistedPortForwardingRules } from '../../domain/portForwardingPersistence';
import { sanitizeHostsForSync, type SyncPayload } from '../../domain/sync';
import type { PortForwardingRule } from '../../domain/models';

function sanitizePortForwardingRulesForSync(
  rules: PortForwardingRule[] | undefined,
): PortForwardingRule[] | undefined {
  if (!rules) return rules;
  return toPersistedPortForwardingRules(rules).map((rule) => ({
    ...rule,
    lastUsedAt: undefined,
  }));
}

/**
 * Hash the local auto-sync snapshot. When AI chat cloud sync is disabled the
 * builder omits `aiSessions`, so hashes used for skip-after-apply must ignore
 * remote chats that a merge copied onto an otherwise unchanged vault payload.
 */
export function getSyncPayloadDataHash(
  payload: SyncPayload,
  options: { includeAiSessions?: boolean } = {},
): string {
  const includeAiSessions = options.includeAiSessions ?? payload.aiSessions !== undefined;
  return JSON.stringify({
    monitorPanels: payload.monitorPanels,
    hosts: sanitizeHostsForSync(payload.hosts),
    keys: payload.keys,
    identities: payload.identities,
    proxyProfiles: payload.proxyProfiles,
    snippets: payload.snippets,
    customGroups: payload.customGroups,
    snippetPackages: payload.snippetPackages,
    notes: payload.notes,
    noteGroups: payload.noteGroups,
    portForwardingRules: sanitizePortForwardingRulesForSync(payload.portForwardingRules),
    browserBookmarks: payload.browserBookmarks,
    groupConfigs: payload.groupConfigs,
    settings: payload.settings,
    pluginSidecars: payload.pluginSidecars,
    ...(includeAiSessions ? { aiSessions: payload.aiSessions } : {}),
  });
}
