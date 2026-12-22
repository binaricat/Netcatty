import { useEffect, useState } from 'react';
import type { TerminalGitChangesResult } from '../../domain/terminalGitChanges';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import { getTerminalDirectory, subscribeTerminalDirectoryRefresh } from './terminalDirectoryRegistry';
import type { useComposeGitBranch } from './useComposeGitBranch';

const POLL_MS = 10_000;
const REFRESH_DELAY_MS = 150;
const MIN_READ_INTERVAL_MS = 1000;
const loading = { kind: 'loading' } as const;
const unavailable = { kind: 'unavailable' } as const;
type Scope = NonNullable<ReturnType<typeof useComposeGitBranch>['scope']>;

export function useComposeGitChanges(scope: Scope | null, worktreeRoot: string | undefined) {
  const readChanges = netcattyBridge.get()?.readLocalSessionGitChanges;
  const [snapshot, setSnapshot] = useState<{
    scope: Scope;
    worktreeRoot: string;
    result: TerminalGitChangesResult;
  } | null>(null);

  useEffect(() => {
    if (!scope || !worktreeRoot || !readChanges) return;
    const { sessionId, controller, backendId, cwd } = scope;
    const request = (refresh: boolean) => readChanges(backendId, cwd, worktreeRoot, refresh);
    const publish = (result: TerminalGitChangesResult) => setSnapshot({ scope, worktreeRoot, result });
    const visibility = typeof document === 'undefined' ? null : document;
    let active = true;
    let pending = false;
    let lastCompletedAt = -Infinity;
    let refreshAgain = false;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const isCurrent = () => active && getTerminalDirectory(sessionId) === controller
      && controller.getConfirmedCwd() === cwd;
    const canSchedule = () => isCurrent() && visibility?.visibilityState !== 'hidden';
    const schedule = (delay: number, refresh = false) => {
      clearTimeout(timer);
      if (!canSchedule()) return;
      if (pending) {
        refreshAgain = true;
        return;
      }
      const cooldown = MIN_READ_INTERVAL_MS - (performance.now() - lastCompletedAt);
      timer = setTimeout(() => { void read(refresh); }, Math.max(delay, cooldown));
    };
    async function read(refresh: boolean) {
      if (!canSchedule()) return;
      pending = true;
      let result: TerminalGitChangesResult;
      try {
        result = await request(refresh);
      } catch {
        result = unavailable;
      }
      if (isCurrent()) publish(result);
      pending = false;
      lastCompletedAt = performance.now();
      const again = refreshAgain;
      refreshAgain = false;
      schedule(again ? REFRESH_DELAY_MS : POLL_MS, again);
    }

    const onVisibilityChange = () => schedule(0, true);
    visibility?.addEventListener('visibilitychange', onVisibilityChange);
    const unsubscribe = subscribeTerminalDirectoryRefresh(sessionId, () => schedule(REFRESH_DELAY_MS, true));
    schedule(0);
    return () => {
      active = false;
      clearTimeout(timer);
      visibility?.removeEventListener('visibilitychange', onVisibilityChange);
      unsubscribe();
    };
  }, [scope, worktreeRoot, readChanges]);

  if (!scope || !worktreeRoot || !readChanges) return null;
  return snapshot?.scope === scope && snapshot.worktreeRoot === worktreeRoot ? snapshot.result : loading;
}
