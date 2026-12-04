import { isAbsoluteDirectoryPath } from './directoryPath';

export type TerminalGitHead =
  | Readonly<{ kind: 'branch'; worktreeRoot: string; name: string }>
  | Readonly<{ kind: 'detached'; worktreeRoot: string; hash: string }>;

export type TerminalGitHeadResult = TerminalGitHead | Readonly<{ kind: 'outside-worktree' | 'unavailable' }>;

export type TerminalGitBranchesResult = Readonly<{ kind: 'unavailable' }>
  | Readonly<{ kind: 'branches'; head: TerminalGitHead; branches: readonly string[] }>;

function quoteBranchName(name: string): string | null {
  if (!name || name.startsWith('-') || name.includes('\\')
    || Array.from(name).some(char => char.charCodeAt(0) <= 32 || char.charCodeAt(0) === 127)) return null;
  return quoteShellArgument(name);
}

// Escaping backslashes outside single quotes also works in fish.
function quoteShellArgument(value: string): string {
  return "'" + value.replace(/[\\']/g, char => "'\\" + char + "'") + "'";
}

const clearGitRepositoryOverrides = 'vars=$(git rev-parse --local-env-vars) && unset $vars';

export function gitSwitchCommand(worktreeRoot: string, name: string): string | null {
  if (!isAbsoluteDirectoryPath(worktreeRoot, 'posix')) return null;
  const branch = quoteBranchName(name);
  if (!branch) return null;
  // Clear the shell's Git repository overrides in a child process, then pin
  // both Git paths. A missing worktree must not fall back to a parent repo.
  const script = `${clearGitRepositoryOverrides} && exec git -C "$1" --git-dir=.git --work-tree=. switch --no-guess -- "$2"`;
  return `/bin/sh -c '${script}' sh ${quoteShellArgument(worktreeRoot)} ${branch}`;
}

export function gitDeleteBranchCommand(name: string): string | null {
  const branch = quoteBranchName(name);
  return branch ? `git branch -d -- ${branch}` : null;
}

export function scopeGitBranchDraft(worktreeRoot: string, text: string): string | null {
  if (!isAbsoluteDirectoryPath(worktreeRoot, 'posix')) return null;
  // Keep the edited command intact and scope Git in its child shell.
  const script = `${clearGitRepositoryOverrides} && export GIT_DIR="$1/.git" GIT_WORK_TREE="$1" && exec /bin/sh -c "$2"`;
  return `/bin/sh -c '${script}' sh ${quoteShellArgument(worktreeRoot)} ${quoteShellArgument(text)}`;
}
