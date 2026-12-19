import { useEffect, useState } from 'react';
import type { TerminalGitHead } from '../../domain/terminalGitHead';
import type { TerminalPullRequestResult } from '../../domain/terminalPullRequest';
import { netcattyBridge } from '../../infrastructure/services/netcattyBridge';
import { getTerminalDirectory, subscribeTerminalDirectoryRefresh } from './terminalDirectoryRegistry';
import type { useComposeGitBranch } from './useComposeGitBranch';

const POLL_MS = 60_000;
const REFRESH_DELAY_MS = 350;
const MIN_READ_INTERVAL_MS = 2000;
const loading = { kind: 'loading' } as const;
const unavailable = { kind: 'unavailable' } as const;

type Scope = NonNullable<ReturnType<typeof useComposeGitBranch>['scope']>;

export function useComposePullRequest(scope: Scope | null, head: TerminalGitHead | null) {
  const bridge = netcattyBridge.get();
  const readPullRequest = bridge?.readLocalSessionGitPullRequest;
  const worktreeRoot = head?.kind === 'branch' ? head.worktreeRoot : undefined;
  const branch = head?.kind === 'branch' ? head.name : undefined;
  const [snapshot, setSnapshot] = useState<{
    scope: Scope;
    worktreeRoot: string;
    branch: string;
    result: TerminalPullRequestResult;
  } | null>(null);

  useEffect(() => {
    if (!scope || !worktreeRoot || !branch || !readPullRequest) return;
    const { controller, sessionId, cwd, backendId } = scope;
    const request = () => readPullRequest(backendId, cwd, worktreeRoot, branch);
    const publish = (result: TerminalPullRequestResult) => setSnapshot({ scope, worktreeRoot, branch, result });
    const visibility = typeof document === 'undefined' ? null : document;
    let active = true;
    let pending = false;
    let refreshAgain = false;
    let lastRead = -Infinity;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const isCurrent = () => active && getTerminalDirectory(sessionId) === controller && controller.getConfirmedCwd() === cwd;
    const canRead = () => isCurrent() && visibility?.visibilityState !== 'hidden';
    const schedule = (delay: number) => {
      clearTimeout(timer);
      if (!canRead()) return;
      if (pending) {
        refreshAgain = true;
        return;
      }
      timer = setTimeout(read, Math.max(delay, MIN_READ_INTERVAL_MS - (performance.now() - lastRead)));
    };
    async function read() {
      if (!canRead()) return;
      pending = true;
      lastRead = performance.now();
      let result: TerminalPullRequestResult;
      try {
        result = await request();
      } catch {
        result = unavailable;
      }
      if (canRead() && !refreshAgain) publish(result);
      pending = false;
      const delay = refreshAgain ? REFRESH_DELAY_MS : POLL_MS;
      refreshAgain = false;
      schedule(delay);
    }
    const refresh = () => schedule(REFRESH_DELAY_MS);
    const unsubscribe = subscribeTerminalDirectoryRefresh(sessionId, refresh);
    visibility?.addEventListener('visibilitychange', refresh);
    window.addEventListener('online', refresh);
    window.addEventListener('offline', refresh);
    schedule(0);
    return () => {
      active = false;
      clearTimeout(timer);
      unsubscribe();
      visibility?.removeEventListener('visibilitychange', refresh);
      window.removeEventListener('online', refresh);
      window.removeEventListener('offline', refresh);
    };
  }, [scope, worktreeRoot, branch, readPullRequest]);

  const result = !scope || !worktreeRoot || !branch || !readPullRequest ? null
    : snapshot?.scope === scope && snapshot.worktreeRoot === worktreeRoot && snapshot.branch === branch ? snapshot.result : loading;
  const openExternal = bridge?.openExternal;
  const open = result?.kind === 'pull-request' && openExternal
    ? () => { void openExternal(result.url).catch(() => {}); }
    : undefined;
  return { result, open };
}
