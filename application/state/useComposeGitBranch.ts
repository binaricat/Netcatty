import { DirectoryPickerError } from '../../domain/directoryPicker';
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { gitSwitchCommand, type TerminalGitHead } from '../../domain/terminalGitHead';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import { getTerminalDirectory, subscribeTerminalDirectories, subscribeTerminalDirectoryRefresh } from './terminalDirectoryRegistry';
import type { TerminalDirectoryController } from './terminalDirectoryController';

const noCwd = () => null;
const noSubscription = () => () => {};
const REFRESH_DELAY_MS = 150;

export function useComposeGitBranch(sessionId: string) {
  const controller = useSyncExternalStore(subscribeTerminalDirectories, () => getTerminalDirectory(sessionId), () => null);
  const backendId = controller?.localPosixSessionId;
  const cwd = useSyncExternalStore(
    backendId ? controller.subscribeCwd : noSubscription,
    backendId ? controller.getConfirmedCwd : noCwd,
    noCwd,
  );
  const [result, setResult] = useState<{ controller: TerminalDirectoryController; cwd: string; head: TerminalGitHead | null } | null>(null);

  const scope = useMemo(() => controller && backendId && cwd ? { controller, backendId, cwd, sessionId } : null,
    [backendId, controller, cwd, sessionId]);
  const isCurrent = () => scope !== null && getTerminalDirectory(sessionId) === scope.controller
    && scope.controller.getConfirmedCwd() === scope.cwd;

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

  const head = result?.controller === controller && result.cwd === cwd ? result.head : null;
  const bridge = netcattyBridge.get();
  return {
    head,
    scope,
    canSwitch: Boolean(bridge?.listLocalSessionGitBranches),
    async list(worktreeRoot: string) {
      try {
        if (scope && isCurrent()) {
          const next = await bridge?.listLocalSessionGitBranches?.(scope.backendId, scope.cwd, worktreeRoot);
          if (isCurrent() && next) return next;
        }
      } catch { /* The menu displays the unavailable state. */ }
      return { kind: 'unavailable' } as const;
    },
    async switchBranch(worktreeRoot: string, name: string, signal: AbortSignal): Promise<'sent' | 'busy' | 'unavailable'> {
      const command = gitSwitchCommand(worktreeRoot, name);
      if (!command || !scope || !isCurrent()) return 'unavailable';
      try {
        await scope.controller.sendLocalCommand(command, scope.cwd, signal);
        return 'sent';
      } catch (error) {
        return error instanceof DirectoryPickerError && error.code === 'busy' ? 'busy' : 'unavailable';
      }
    },
  };
}
