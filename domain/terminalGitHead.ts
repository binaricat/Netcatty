export type TerminalGitHead =
  | Readonly<{ kind: 'branch'; worktreeRoot: string; name: string }>
  | Readonly<{ kind: 'detached'; worktreeRoot: string; hash: string }>;

export type TerminalGitHeadResult = TerminalGitHead | Readonly<{ kind: 'outside-worktree' | 'unavailable' }>;
