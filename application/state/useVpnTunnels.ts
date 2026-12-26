import { useCallback, useEffect, useSyncExternalStore } from "react";
import type { VpnProfile, VpnTunnelStatus } from "../../domain/models";
import { resolveVpnRuntimeConfig } from "../../domain/vpn";
import {
  netcattyBridge,
  type VpnImportOvpnResult,
  type VpnPickKeyFileResult,
  type VpnTestConnectionResult,
} from "../../infrastructure/services/netcattyBridge";

type Listener = () => void;

const listeners = new Set<Listener>();
let statusMapSnapshot: Readonly<Record<string, VpnTunnelStatus>> = Object.freeze({});
let activeSubscribers = 0;
let ipcUnsubscribe: (() => void) | null = null;

function emitChange() {
  for (const listener of listeners) {
    listener();
  }
}

function applyStatusUpdate(status: VpnTunnelStatus) {
  if (!status?.profileId) return;
  const next = { ...statusMapSnapshot };
  if (status.state === "disconnected" && status.activeSessions === 0 && !status.error) {
    delete next[status.profileId];
  } else {
    next[status.profileId] = status;
  }
  statusMapSnapshot = Object.freeze(next);
  emitChange();
}

function replaceStatuses(list: VpnTunnelStatus[]) {
  const next: Record<string, VpnTunnelStatus> = {};
  for (const item of list) {
    if (!item?.profileId) continue;
    if (item.state === "disconnected" && item.activeSessions === 0 && !item.error) continue;
    next[item.profileId] = item;
  }
  statusMapSnapshot = Object.freeze(next);
  emitChange();
}

function ensureSubscribed() {
  activeSubscribers += 1;
  if (activeSubscribers !== 1) return;
  const vpn = netcattyBridge.get()?.vpn;
  if (!vpn) return;
  ipcUnsubscribe = vpn.onStatus((update) => {
    if (Array.isArray(update)) replaceStatuses(update);
    else applyStatusUpdate(update);
  });
  void vpn.subscribe().catch(() => {
    // Ignore bridge unavailable in web/test mode
  });
}

function releaseSubscription() {
  activeSubscribers = Math.max(0, activeSubscribers - 1);
  if (activeSubscribers > 0) return;
  ipcUnsubscribe?.();
  ipcUnsubscribe = null;
  const vpn = netcattyBridge.get()?.vpn;
  void vpn?.unsubscribe?.().catch(() => {});
}

function subscribeStore(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getStoreSnapshot(): Readonly<Record<string, VpnTunnelStatus>> {
  return statusMapSnapshot;
}

function cleanIpcErrorMessage(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err);
  return raw.replace(/^Error invoking remote method '[^']+':\s*(?:Error:\s*)?/i, "").trim() || raw;
}

export function useVpnTunnels() {
  const statusesByProfileId = useSyncExternalStore(
    subscribeStore,
    getStoreSnapshot,
    getStoreSnapshot,
  );

  useEffect(() => {
    ensureSubscribed();
    return () => {
      releaseSubscription();
    };
  }, []);

  const connectVpn = useCallback(async (profile: VpnProfile): Promise<VpnTunnelStatus> => {
    const vpn = netcattyBridge.get()?.vpn;
    if (!vpn) throw new Error("VPN bridge is not available in this environment.");
    const runtime = resolveVpnRuntimeConfig(profile);
    if (!runtime) {
      throw new Error("VPN profile configuration is incomplete or encrypted.");
    }
    try {
      return await vpn.connect(runtime);
    } catch (err) {
      throw new Error(cleanIpcErrorMessage(err));
    }
  }, []);

  const disconnectVpn = useCallback(async (profileId: string): Promise<void> => {
    const vpn = netcattyBridge.get()?.vpn;
    if (!vpn) return;
    await vpn.disconnect(profileId);
  }, []);

  const testVpnConnection = useCallback(
    async (profile: VpnProfile, testId?: string): Promise<VpnTestConnectionResult> => {
      const vpn = netcattyBridge.get()?.vpn;
      if (!vpn) {
        return { ok: false, error: "VPN bridge is not available in this environment." };
      }
      const runtime = resolveVpnRuntimeConfig(profile);
      if (!runtime) {
        return { ok: false, error: "VPN profile configuration is incomplete or encrypted." };
      }
      return vpn.testConnection(runtime, testId);
    },
    [],
  );

  const cancelVpnTestConnection = useCallback(async (testId?: string): Promise<boolean> => {
    const vpn = netcattyBridge.get()?.vpn;
    if (!vpn?.cancelTestConnection) return false;
    try {
      return await vpn.cancelTestConnection(testId);
    } catch {
      return false;
    }
  }, []);

  const importOvpnFile = useCallback(
    async (): Promise<VpnImportOvpnResult> => {
      const vpn = netcattyBridge.get()?.vpn;
      if (!vpn) {
        return { canceled: true, error: "VPN bridge is not available in this environment." };
      }
      return vpn.importOvpnFile();
    },
    [],
  );

  const pickVpnKeyFile = useCallback(
    async (title?: string): Promise<VpnPickKeyFileResult> => {
      const vpn = netcattyBridge.get()?.vpn;
      if (!vpn?.pickKeyFile) {
        return { canceled: true, error: "VPN bridge is not available in this environment." };
      }
      return vpn.pickKeyFile(title ? { title } : undefined);
    },
    [],
  );

  return {
    statusesByProfileId,
    connectVpn,
    disconnectVpn,
    testVpnConnection,
    cancelVpnTestConnection,
    importOvpnFile,
    pickVpnKeyFile,
  };
}
