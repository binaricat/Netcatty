const path = require('node:path');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { getShellEnv } = require('./ai/shellUtils.cjs');

const run = promisify(execFile);
const unavailable = Object.freeze({ kind: 'unavailable' });
const outsideWorktree = Object.freeze({ kind: 'outside-worktree' });

async function readLocalGitHead(cwd, pathOverride) {
  if (typeof cwd !== 'string' || cwd.length > 8192 || !path.posix.isAbsolute(cwd)
    || Array.from(cwd).some(char => char.charCodeAt(0) < 32 || char.charCodeAt(0) === 127)) return unavailable;

  // Git should resolve the worktree from cwd, even if Netcatty was launched
  // from a shell that exported repository-specific overrides.
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')));
  env.LC_ALL = 'C';
  env.GIT_TERMINAL_PROMPT = '0';
  env.GIT_OPTIONAL_LOCKS = '0';
  env.GIT_NO_LAZY_FETCH = '1';
  const shellPath = pathOverride ?? (await getShellEnv()).PATH;
  const searchPath = (shellPath ?? '').split(path.delimiter).filter(entry => path.posix.isAbsolute(entry)).join(path.delimiter);
  if (!searchPath && pathOverride !== undefined) return unavailable;
  env.PATH = searchPath || '/usr/bin:/bin';
  const git = async (directory, args) => {
    const { stdout } = await run('git', args, { cwd: directory, env, timeout: 2000, maxBuffer: 16384 });
    return stdout.replace(/\n$/, '');
  };

  try {
    const worktreeRoot = await git(cwd, ['rev-parse', '--show-toplevel']);
    if (!path.posix.isAbsolute(worktreeRoot)) return unavailable;
    try {
      const ref = await git(worktreeRoot, ['symbolic-ref', '--quiet', 'HEAD']);
      if (!ref.startsWith('refs/heads/')) return unavailable;
      return { kind: 'branch', worktreeRoot, name: ref.slice('refs/heads/'.length) };
    } catch (error) {
      if (error.code !== 1) return unavailable;
      const hash = await git(worktreeRoot, ['rev-parse', '--short', 'HEAD']);
      return /^[a-f0-9]+$/.test(hash) ? { kind: 'detached', worktreeRoot, hash } : unavailable;
    }
  } catch (error) {
    return /^fatal: (not a git repository|this operation must be run in a work tree)\b/.test(error.stderr ?? '')
      ? outsideWorktree : unavailable;
  }
}

module.exports = { readLocalGitHead };
