import { useEffect, useState, useSyncExternalStore } from 'react';
import type { TerminalGitHead } from '../../domain/terminalGitHead';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import { getTerminalDirectory, subscribeTerminalDirectories, subscribeTerminalDirectoryRefresh } from './terminalDirectoryRegistry';
import type { TerminalDirectoryController } from './terminalDirectoryController';

const noCwd = () => null;
const noSubscription = () => () => {};
const REFRESH_DELAY_MS = 150;

export function useComposeGitBranch(sessionId: string): TerminalGitHead | null {
  const controller = useSyncExternalStore(subscribeTerminalDirectories, () => getTerminalDirectory(sessionId), () => null);
  const backendId = controller?.localPosixSessionId;
  const cwd = useSyncExternalStore(
    backendId ? controller.subscribeCwd : noSubscription,
    backendId ? controller.getConfirmedCwd : noCwd,
    noCwd,
  );
  const [result, setResult] = useState<{ controller: TerminalDirectoryController; cwd: string; head: TerminalGitHead | null } | null>(null);

  useEffect(() => {
    const bridge = netcattyBridge.get();
    if (!controller || !backendId || !cwd || !bridge?.readLocalSessionGitHead) return;
    let active = true;
    let pending = false;
    let refreshAgain = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const isCurrent = () => active && getTerminalDirectory(sessionId) === controller && controller.getConfirmedCwd() === cwd;

    const read = async () => {
      if (!isCurrent()) return;
      pending = true;
      try {
        const next = await bridge.readLocalSessionGitHead?.(backendId, cwd);
        if (isCurrent() && !refreshAgain) {
          setResult({ controller, cwd, head: next?.kind === 'branch' || next?.kind === 'detached' ? next : null });
        }
      } catch {
        if (isCurrent() && !refreshAgain) setResult({ controller, cwd, head: null });
      } finally {
        pending = false;
        if (refreshAgain && active) {
          refreshAgain = false;
          schedule();
        }
      }
    };
    const schedule = () => {
      if (pending) {
        refreshAgain = true;
        return;
      }
      clearTimeout(timer);
      timer = setTimeout(() => { void read(); }, REFRESH_DELAY_MS);
    };
    schedule();
    const unsubscribe = subscribeTerminalDirectoryRefresh(sessionId, schedule);
    return () => {
      active = false;
      clearTimeout(timer);
      unsubscribe();
      setResult(current => current?.controller === controller && current.cwd === cwd ? null : current);
    };
  }, [backendId, controller, cwd, sessionId]);

  return result?.controller === controller && result.cwd === cwd ? result.head : null;
}
