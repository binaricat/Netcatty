import { useCallback, useEffect, useState } from "react";
import { netcattyBridge } from "../../infrastructure/services/netcattyBridge";

export type ApplicationInfo = {
  name: string;
  version: string;
  platform: string;
};

export type SshAgentStatus = {
  running: boolean;
  startupType: string | null;
  error: string | null;
};

type SshAgentQuery = {
  identityAgent?: string;
  agentForwarding?: boolean;
  hostname?: string;
  port?: number;
  username?: string;
};

export const useApplicationBackend = () => {
  const openExternal = useCallback(async (url: string) => {
    const bridge = netcattyBridge.get();
    if (bridge?.openExternal) {
      // Bridge resolves on success (either via system browser or in-app
      // fallback window) and rejects only when both paths fail. Let the
      // rejection propagate so callers can present a user-facing message.
      await bridge.openExternal(url);
      return;
    }
    // Fallback for non-Electron environments (tests, dev server, etc.).
    window.open(url, "_blank", "noopener,noreferrer");
  }, []);

  const getApplicationInfo = useCallback(async (): Promise<ApplicationInfo | null> => {
    const bridge = netcattyBridge.get();
    const info = await bridge?.getAppInfo?.();
    return info ?? null;
  }, []);

  const checkSshAgent = useCallback(async (options?: SshAgentQuery): Promise<SshAgentStatus | null> => {
    const bridge = netcattyBridge.get();
    const status = await bridge?.checkSshAgent?.(options);
    return status ?? null;
  }, []);

  return { openExternal, getApplicationInfo, checkSshAgent };
};

export function useSshAgentStatus(query: SshAgentQuery | null): SshAgentStatus | null {
  const { checkSshAgent } = useApplicationBackend();
  const [status, setStatus] = useState<SshAgentStatus | null>(null);
  const enabled = query !== null;
  const { identityAgent, agentForwarding, hostname, port, username } = query ?? {};

  useEffect(() => {
    setStatus(null);
    if (!enabled) return;
    let cancelled = false;
    const timer = setTimeout(async () => {
      const result = await checkSshAgent({ identityAgent, agentForwarding, hostname, port, username })
        .catch(() => null);
      if (!cancelled) setStatus(result);
    }, 200);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [agentForwarding, checkSshAgent, enabled, hostname, identityAgent, port, username]);

  return status;
}
