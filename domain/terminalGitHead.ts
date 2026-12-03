import { isAbsoluteDirectoryPath } from './directoryPath';

export type TerminalGitHead =
  | Readonly<{ kind: 'branch'; worktreeRoot: string; name: string }>
  | Readonly<{ kind: 'detached'; worktreeRoot: string; hash: string }>;

export type TerminalGitHeadResult = TerminalGitHead | Readonly<{ kind: 'outside-worktree' | 'unavailable' }>;

export type TerminalGitBranchesResult = Readonly<{ kind: 'unavailable' }>
  | Readonly<{ kind: 'branches'; head: TerminalGitHead; branches: readonly string[] }>;

export function gitSwitchCommand(worktreeRoot: string, name: string): string | null {
  // Ref names can contain shell metacharacters, including single quotes.
  if (!isAbsoluteDirectoryPath(worktreeRoot, 'posix')) return null;
  if (!name || name.startsWith('-') || name.includes('\\')
    || Array.from(name).some(char => char.charCodeAt(0) <= 32 || char.charCodeAt(0) === 127)) return null;
  // Clear the shell's Git repository overrides in a child process, then pin
  // both Git paths. A missing worktree must not fall back to a parent repo.
  const script = 'vars=$(git rev-parse --local-env-vars) && unset $vars && exec git -C "$1" --git-dir=.git --work-tree=. switch --no-guess -- "$2"';
  // Escaping backslashes outside single quotes also works in fish.
  const quote = (value: string) => "'" + value.replace(/[\\']/g, char => "'\\" + char + "'") + "'";
  return `/bin/sh -c '${script}' sh ${quote(worktreeRoot)} ${quote(name)}`;
}
