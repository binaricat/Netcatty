export type TerminalGitChangesResult =
  | Readonly<{ kind: 'summary'; files: number; additions: number; deletions: number }>
  | Readonly<{ kind: 'unavailable' }>;
