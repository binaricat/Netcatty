/**
 * Hook for auto-starting port forwarding rules on app launch.
 * This should be used at the App level to ensure auto-start happens
 * when the application starts, not when the user navigates to the port forwarding page.
 */
import { useCallback, useEffect, useRef } from "react";
import { GroupConfig, Host, Identity, KnownHost, PortForwardingRule, ProxyProfile, SSHKey } from "../../domain/models";
import { resolveGroupDefaults, applyGroupDefaults } from "../../domain/groupConfig";
import { materializeHostProxyProfile } from "../../domain/proxyProfiles";
import { STORAGE_KEY_PORT_FORWARDING } from "../../infrastructure/config/storageKeys";
import { isPortForwardingAutoReconnectEnabled } from "../../domain/portForwardingReconnect";
import { localStorageAdapter } from "../../infrastructure/persistence/localStorageAdapter";
import {
  getActiveConnection,
  isReconnectRecoveryEligible,
  nudgePendingReconnect,
  resetReconnectAttempts,
  setReconnectCallback,
  startPortForward,
  syncWithBackend,
} from "../../infrastructure/services/portForwardingService";
import { logger } from "../../lib/logger";
import { applyPortForwardingRuntimeStatus } from "./usePortForwardingState";

export interface UsePortForwardingAutoStartOptions {
  enabled?: boolean;
  isVaultInitialized: boolean;
  hosts: Host[];
  keys: SSHKey[];
  identities: Identity[];
  proxyProfiles: ProxyProfile[];
  groupConfigs: GroupConfig[];
  knownHosts?: KnownHost[];
  terminalSettings?: { keepaliveInterval: number; keepaliveCountMax: number };
}

const AUTO_START_PROXY_NOT_READY_ERROR = "Proxy or jump host configuration is not ready";
const AUTO_START_AUTH_NOT_READY_ERROR = "Host authentication configuration is not ready";

export const isAutoStartProxyReady = (
  host: Host,
  allHosts: Host[],
  proxyProfiles: ProxyProfile[],
  groupConfigs: GroupConfig[],
  seen = new Set<string>(),
): boolean => {
  if (!host || seen.has(host.id)) return true;
  seen.add(host.id);

  const validProxyProfileIds: ReadonlySet<string> = new Set(proxyProfiles.map((profile) => profile.id));
  const rawGroupDefaults = host.group
    ? resolveGroupDefaults(host.group, groupConfigs)
    : {};
  const groupDefaults = host.group
    ? resolveGroupDefaults(host.group, groupConfigs, { validProxyProfileIds })
    : {};
  const missingHostProxyProfile = Boolean(
    host.proxyProfileId && !validProxyProfileIds.has(host.proxyProfileId),
  );
  const missingGroupProxyProfile = Boolean(
    !host.directProxy &&
    !host.proxyConfig &&
    !host.proxyProfileId &&
    rawGroupDefaults.proxyProfileId &&
    !validProxyProfileIds.has(rawGroupDefaults.proxyProfileId),
  );
  const effectiveHost = applyGroupDefaults(host, groupDefaults, { validProxyProfileIds });
  const hasProxyReplacement = Boolean(
    effectiveHost.proxyConfig ||
    (effectiveHost.proxyProfileId && validProxyProfileIds.has(effectiveHost.proxyProfileId)),
  );

  if ((missingHostProxyProfile || missingGroupProxyProfile) && !hasProxyReplacement) {
    return false;
  }

  const chainIds = effectiveHost.hostChain?.hostIds || [];
  for (const chainId of chainIds) {
    const chainHost = allHosts.find((candidate) => candidate.id === chainId);
    if (!chainHost) return false;
    if (!isAutoStartProxyReady(chainHost, allHosts, proxyProfiles, groupConfigs, seen)) return false;
  }

  return true;
};

export const getAutoStartRuleBlockReason = (
  rule: PortForwardingRule,
  hosts: Host[],
  proxyProfiles: ProxyProfile[],
  groupConfigs: GroupConfig[],
  isHostAuthReady: (host: Host) => boolean,
): string | undefined => {
  if (!rule.hostId) return "Rule host is not configured";
  const host = hosts.find((candidate) => candidate.id === rule.hostId);
  if (!host) return "Host not found";
  if (!isHostAuthReady(host)) return AUTO_START_AUTH_NOT_READY_ERROR;
  if (!isAutoStartProxyReady(host, hosts, proxyProfiles, groupConfigs)) {
    return AUTO_START_PROXY_NOT_READY_ERROR;
  }
  return undefined;
};

export const isPortForwardingAutoStartEnabled = (
  rules: PortForwardingRule[],
  ruleId: string,
): boolean => rules.some((rule) => rule.id === ruleId && rule.autoStart === true);

export const isPortForwardingReconnectRequested = (
  rules: PortForwardingRule[],
  ruleId: string,
): boolean => rules.some((rule) => rule.id === ruleId && isPortForwardingAutoReconnectEnabled(rule));

export const shouldStartPortForwardingAutoStartRule = (
  rule: PortForwardingRule,
  connection?: { status: PortForwardingRule["status"] },
): boolean => rule.autoStart === true && (
  !connection || connection.status === "inactive" || connection.status === "error"
);

/**
 * Network-recovery counterpart of `shouldStartPortForwardingAutoStartRule`:
 * unlike launch-time auto-start, rules that only opt in via `autoReconnect`
 * are also restarted after network restoration.
 */
export const shouldRestartPortForwardingReconnectRule = (
  rule: PortForwardingRule,
  connection?: { status: PortForwardingRule["status"] },
): boolean => isPortForwardingAutoReconnectEnabled(rule) && (
  !connection || connection.status === "inactive" || connection.status === "error"
);

export const recoverPortForwardingAutoStartAfterNetworkRestore = async (
  restartAutoStartRules: (recoverableRuleIds: ReadonlySet<string>) => Promise<void>,
): Promise<void> => {
  const rules = localStorageAdapter.read<PortForwardingRule[]>(
    STORAGE_KEY_PORT_FORWARDING,
  ) ?? [];
  const recoverableRuleIds = new Set<string>();
  for (const rule of rules) {
    if (isPortForwardingAutoReconnectEnabled(rule) && resetReconnectAttempts(rule.id)) {
      recoverableRuleIds.add(rule.id);
    }
  }
  if (recoverableRuleIds.size > 0) {
    await restartAutoStartRules(recoverableRuleIds);
  }
};

interface PortForwardingNetworkRecoveryTarget {
  addEventListener: (type: "online", listener: EventListener) => void;
  removeEventListener: (type: "online", listener: EventListener) => void;
}

export const subscribeToPortForwardingNetworkRecovery = (
  target: PortForwardingNetworkRecoveryTarget,
  restartAutoStartRules: (recoverableRuleIds: ReadonlySet<string>) => Promise<void>,
): (() => void) => {
  let restartInFlight: Promise<void> | undefined;
  const handleOnline: EventListener = () => {
    if (restartInFlight) return;
    restartInFlight = recoverPortForwardingAutoStartAfterNetworkRestore(restartAutoStartRules)
      .catch((error: unknown) => {
        logger.warn("[PortForwardingAutoStart] Network recovery restart failed:", error);
      })
      .finally(() => {
        restartInFlight = undefined;
      });
  };

  target.addEventListener("online", handleOnline);
  return () => target.removeEventListener("online", handleOnline);
};

interface RunPortForwardingAutoStartOptions {
  hosts: Host[];
  keys: SSHKey[];
  identities: Identity[];
  proxyProfiles: ProxyProfile[];
  groupConfigs: GroupConfig[];
  knownHosts: KnownHost[];
  terminalSettings?: { keepaliveInterval: number; keepaliveCountMax: number };
  isHostAuthReady: (host: Host) => boolean;
  resolveEffectiveHost: (host: Host) => Host;
  updateStoredRuleStatus: (
    ruleId: string,
    status: PortForwardingRule["status"],
    error?: string,
  ) => void;
  recoveryRuleIds?: ReadonlySet<string>;
}

export const runPortForwardingAutoStart = async ({
  hosts,
  keys,
  identities,
  proxyProfiles,
  groupConfigs,
  knownHosts,
  terminalSettings,
  isHostAuthReady,
  resolveEffectiveHost,
  updateStoredRuleStatus,
  recoveryRuleIds,
}: RunPortForwardingAutoStartOptions): Promise<void> => {
  await syncWithBackend({
    shouldReconnect: (ruleId) => isPortForwardingReconnectRequested(
      localStorageAdapter.read<PortForwardingRule[]>(STORAGE_KEY_PORT_FORWARDING) ?? [],
      ruleId,
    ),
    onStatusChange: (ruleId, status, error) => {
      updateStoredRuleStatus(ruleId, status, error);
    },
  });

  const rules = localStorageAdapter.read<PortForwardingRule[]>(
    STORAGE_KEY_PORT_FORWARDING,
  ) ?? [];

  if (recoveryRuleIds) {
    // Nudge rules waiting on a long backoff timer so they retry immediately
    // after the network comes back online instead of waiting up to 60s.
    for (const rule of rules) {
      if (!recoveryRuleIds.has(rule.id)) continue;
      if (!isPortForwardingAutoReconnectEnabled(rule)) continue;
      if (!isReconnectRecoveryEligible(rule.id)) continue;
      nudgePendingReconnect(rule.id);
    }
    return;
  }

  const autoStartRules = rules.filter((rule) =>
    shouldStartPortForwardingAutoStartRule(rule, getActiveConnection(rule.id)),
  );

  if (autoStartRules.length === 0) return;
  logger.info(`[PortForwardingAutoStart] Starting ${autoStartRules.length} auto-start rules`);
  const effectiveHosts = hosts.map((host) => resolveEffectiveHost(host));

  for (const rule of autoStartRules) {
    const rawHost = hosts.find((host) => host.id === rule.hostId);
    const blockReason = getAutoStartRuleBlockReason(
      rule,
      hosts,
      proxyProfiles,
      groupConfigs,
      isHostAuthReady,
    );
    if (blockReason) {
      updateStoredRuleStatus(rule.id, "error", blockReason);
      continue;
    }

    if (!rawHost) continue;
    void startPortForward(
      rule,
      resolveEffectiveHost(rawHost),
      effectiveHosts,
      keys,
      identities,
      (status, error) => {
        updateStoredRuleStatus(rule.id, status, error);
      },
      true,
      terminalSettings,
      knownHosts,
    );
  }
};

/**
 * Auto-starts port forwarding rules that have autoStart enabled.
 * This hook should be called at the App level to run on app launch.
 */
export const usePortForwardingAutoStart = ({
  enabled = true,
  isVaultInitialized,
  hosts,
  keys,
  identities,
  proxyProfiles,
  groupConfigs,
  knownHosts = [],
  terminalSettings,
}: UsePortForwardingAutoStartOptions): void => {
  const autoStartExecutedRef = useRef(false);
  const hostsRef = useRef<Host[]>(hosts);
  const keysRef = useRef<SSHKey[]>(keys);
  const identitiesRef = useRef<Identity[]>(identities);
  const proxyProfilesRef = useRef<ProxyProfile[]>(proxyProfiles);
  const groupConfigsRef = useRef<GroupConfig[]>(groupConfigs);
  const knownHostsRef = useRef<KnownHost[]>(knownHosts);
  const terminalSettingsRef = useRef(terminalSettings);
  terminalSettingsRef.current = terminalSettings;

  const isHostAuthReady = useCallback((host: Host, seen = new Set<string>()): boolean => {
    if (!host || seen.has(host.id)) return true;
    seen.add(host.id);

    if (host.identityId) {
      const identity = identitiesRef.current.find((candidate) => candidate.id === host.identityId);
      if (!identity) return false;
      if (identity.keyId && !keysRef.current.some((key) => key.id === identity.keyId)) {
        return false;
      }
    }
    if (host.identityFileId && !keysRef.current.some((key) => key.id === host.identityFileId)) {
      return false;
    }

    const chainIds = host.hostChain?.hostIds || [];
    for (const chainId of chainIds) {
      const chainHost = hostsRef.current.find((candidate) => candidate.id === chainId);
      if (!chainHost) return false;
      if (!isHostAuthReady(chainHost, seen)) return false;
    }

    return true;
  }, []);

  // Keep refs in sync
  useEffect(() => {
    hostsRef.current = hosts;
  }, [hosts]);

  useEffect(() => {
    keysRef.current = keys;
  }, [keys]);

  useEffect(() => {
    identitiesRef.current = identities;
  }, [identities]);

  useEffect(() => {
    proxyProfilesRef.current = proxyProfiles;
  }, [proxyProfiles]);

  useEffect(() => {
    groupConfigsRef.current = groupConfigs;
  }, [groupConfigs]);

  useEffect(() => {
    knownHostsRef.current = knownHosts;
  }, [knownHosts]);

  const resolveEffectiveHost = useCallback((host: Host): Host => {
    const validProxyProfileIds: ReadonlySet<string> = new Set(proxyProfilesRef.current.map((profile) => profile.id));
    const withGroupDefaults = host.group
      ? applyGroupDefaults(
          host,
          resolveGroupDefaults(host.group, groupConfigsRef.current, { validProxyProfileIds }),
          { validProxyProfileIds },
        )
      : applyGroupDefaults(host, {}, { validProxyProfileIds });
    return materializeHostProxyProfile(withGroupDefaults, proxyProfilesRef.current);
  }, []);

  const resolveEffectiveHosts = useCallback(
    (items: Host[]): Host[] => items.map((host) => resolveEffectiveHost(host)),
    [resolveEffectiveHost],
  );

  // Runtime phases stay in the in-memory projection only (#2288). Writing
  // active/connecting/error into localStorage would churn sync hashes and
  // fight the main-process authority model.
  const updateStoredRuleStatus = useCallback(
    (ruleId: string, status: PortForwardingRule["status"], error?: string) => {
      applyPortForwardingRuntimeStatus(ruleId, status, error);
    },
    [],
  );

  // Set up the reconnect callback
  useEffect(() => {
    if (!enabled) return;
    const handleReconnect = async (
      ruleId: string,
      onStatusChange: (status: PortForwardingRule["status"], error?: string) => void,
    ) => {
      // Load the current rules from storage
      const rules = localStorageAdapter.read<PortForwardingRule[]>(
        STORAGE_KEY_PORT_FORWARDING,
      ) ?? [];
      
      const rule = rules.find((r) => r.id === ruleId);
      if (!rule) {
        const error = "Rule not found";
        onStatusChange("error", error);
        return { success: false, error };
      }
      if (!rule.hostId) {
        const error = "Rule host is not configured";
        onStatusChange("error", error);
        return { success: false, error };
      }

      const rawHost = hostsRef.current.find((h) => h.id === rule.hostId);
      if (!rawHost) {
        const error = "Host not found";
        onStatusChange("error", error);
        return { success: false, error };
      }
      const blockReason = getAutoStartRuleBlockReason(
        rule,
        hostsRef.current,
        proxyProfilesRef.current,
        groupConfigsRef.current,
        (host) => isHostAuthReady(host),
      );
      if (blockReason) {
        onStatusChange("error", blockReason);
        return { success: false, error: blockReason };
      }

      const host = resolveEffectiveHost(rawHost);
      return startPortForward(rule, host, resolveEffectiveHosts(hostsRef.current), keysRef.current, identitiesRef.current, onStatusChange, true, terminalSettingsRef.current, knownHostsRef.current);
    };

    setReconnectCallback(handleReconnect, (ruleId) => isPortForwardingReconnectRequested(
      localStorageAdapter.read<PortForwardingRule[]>(STORAGE_KEY_PORT_FORWARDING) ?? [],
      ruleId,
    ));
    return () => {
      setReconnectCallback(null);
    };
  }, [enabled, isHostAuthReady, resolveEffectiveHost, resolveEffectiveHosts]);

  const runAutoStart = useCallback((recoveryRuleIds?: ReadonlySet<string>) => runPortForwardingAutoStart({
    hosts: hostsRef.current,
    keys: keysRef.current,
    identities: identitiesRef.current,
    proxyProfiles: proxyProfilesRef.current,
    groupConfigs: groupConfigsRef.current,
    knownHosts: knownHostsRef.current,
    terminalSettings: terminalSettingsRef.current,
    isHostAuthReady: (host) => isHostAuthReady(host),
    resolveEffectiveHost,
    updateStoredRuleStatus,
    recoveryRuleIds,
  }), [isHostAuthReady, resolveEffectiveHost, updateStoredRuleStatus]);

  // Auto-start rules on app launch
  useEffect(() => {
    if (!enabled) return;
    if (autoStartExecutedRef.current) return;
    if (!isVaultInitialized) return;

    // Mark as executed immediately to prevent duplicate runs
    // (React StrictMode or dependency changes could cause re-runs)
    autoStartExecutedRef.current = true;

    void runAutoStart();
  }, [
    enabled,
    isVaultInitialized,
    runAutoStart,
  ]);

  // When the OS reports network restoration, reset backoff counters and nudge
  // any pending backoff timers so tunnels recover immediately instead of
  // waiting out a long (up to 60s) retry interval.
  useEffect(() => {
    if (!enabled || !isVaultInitialized || typeof window === "undefined") return;
    return subscribeToPortForwardingNetworkRecovery(window, runAutoStart);
  }, [enabled, isVaultInitialized, runAutoStart]);
};
