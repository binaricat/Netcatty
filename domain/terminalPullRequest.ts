export type TerminalPullRequestResult =
  | { kind: 'pull-request'; number: number; draft: boolean; url: string }
  | { kind: 'unsupported' | 'none' | 'offline' | 'rate-limited' | 'unavailable' };
