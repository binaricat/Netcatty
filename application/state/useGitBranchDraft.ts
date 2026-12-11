import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import type { GitBranchCommandDraft } from './useComposeGitBranch';

type DraftStatus = 'ready' | 'sending' | 'busy' | 'unavailable' | 'singleLine';

type DraftSnapshot = {
  text: string;
  selectionStart: number;
  selectionEnd: number;
};

export function useGitBranchDraft(sessionId: string, restore: (snapshot: DraftSnapshot) => void) {
  const staged = useRef<{ draft: GitBranchCommandDraft; previous: DraftSnapshot; request?: AbortController } | null>(null);
  const [status, setStatus] = useState<DraftStatus | null>(null);
  const getDraft = useCallback(() => staged.current?.draft ?? null, []);

  const clear = useCallback(() => {
    const current = staged.current;
    if (!current) return;
    staged.current = null;
    current.request?.abort();
    restore(current.previous);
  }, [restore]);

  useLayoutEffect(() => {
    setStatus(null);
    return clear;
  }, [sessionId, clear]);

  const stage = useCallback((draft: GitBranchCommandDraft, previous: DraftSnapshot) => {
    if (staged.current) return false;
    staged.current = { draft, previous };
    setStatus('ready');
    return true;
  }, []);

  const cancel = useCallback(() => {
    clear();
    setStatus(null);
  }, [clear]);

  const send = useCallback(async (text: string) => {
    const current = staged.current;
    if (!current || current.request || !text.trim()) return;
    // The command goes directly to the shell prompt, followed by Enter.
    if (Array.from(text).some(char => char.charCodeAt(0) < 32 || char.charCodeAt(0) === 127)) {
      setStatus('singleLine');
      return;
    }
    const request = new AbortController();
    current.request = request;
    setStatus('sending');
    const result = await current.draft.send(text, request.signal);
    if (staged.current !== current || request.signal.aborted) return;
    current.request = undefined;
    if (result === 'sent') cancel();
    else setStatus(result);
  }, [cancel]);

  return { status, getDraft, stage, cancel, send };
}
