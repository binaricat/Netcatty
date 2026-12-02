export type TerminalGitHead =
  | Readonly<{ kind: 'branch'; worktreeRoot: string; name: string }>
  | Readonly<{ kind: 'detached'; worktreeRoot: string; hash: string }>;

export type TerminalGitHeadResult = TerminalGitHead | Readonly<{ kind: 'outside-worktree' | 'unavailable' }>;

export type TerminalGitBranchesResult = Readonly<{ kind: 'unavailable' }>
  | Readonly<{ kind: 'branches'; head: TerminalGitHead; branches: readonly string[] }>;

export function gitSwitchCommand(name: string): string | null {
  // Ref names can contain shell metacharacters, including single quotes.
  if (!name || name.startsWith('-') || name.includes('\\')
    || Array.from(name).some(char => char.charCodeAt(0) <= 32 || char.charCodeAt(0) === 127)) return null;
  return `git switch --no-guess -- '${name.replaceAll("'", "'\\''")}'`;
}
