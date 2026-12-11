const path = require('node:path');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { isPosixDirectoryPath } = require('./sessionPosixDirectoryReader.cjs');
const { getShellEnv } = require('./ai/shellUtils.cjs');

const run = promisify(execFile);
const unavailable = Object.freeze({ kind: 'unavailable' });
const outsideWorktree = Object.freeze({ kind: 'outside-worktree' });

const branchPrefix = 'refs/heads/';

async function createGitRunner(pathOverride) {
  // Git should resolve the worktree from cwd, even if Netcatty was launched
  // from a shell that exported repository-specific overrides.
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')));
  env.LC_ALL = 'C';
  env.GIT_TERMINAL_PROMPT = '0';
  env.GIT_OPTIONAL_LOCKS = '0';
  env.GIT_NO_LAZY_FETCH = '1';
  env.GIT_ALLOW_PROTOCOL = ''; // Also prevent implicit fetches on older Git.
  const shellPath = pathOverride ?? (await getShellEnv()).PATH;
  const searchPath = (shellPath ?? '').split(path.delimiter).filter(entry => path.posix.isAbsolute(entry)).join(path.delimiter);
  if (!searchPath && pathOverride !== undefined) return null;
  env.PATH = searchPath || '/usr/bin:/bin';
  const git = async (directory, args, options) => {
    const { stdout } = await run('git', args, { cwd: directory, env, timeout: 2000, maxBuffer: 16384, ...options });
    return typeof stdout === 'string' ? stdout.replace(/\n$/, '') : stdout;
  };
  return Object.assign(git, { searchPath: env.PATH });
}

async function readWorktree(git, cwd) {
  try {
    const worktreeRoot = await git(cwd, ['rev-parse', '--show-toplevel']);
    return isPosixDirectoryPath(worktreeRoot) ? { kind: 'worktree', worktreeRoot } : unavailable;
  } catch (error) {
    return /^fatal: (not a git repository|this operation must be run in a work tree)\b/.test(error.stderr ?? '')
      ? outsideWorktree : unavailable;
  }
}

async function readHead(git, cwd) {
  const worktree = await readWorktree(git, cwd);
  if (worktree.kind !== 'worktree') return worktree;
  const { worktreeRoot } = worktree;
  try {
    const ref = await git(worktreeRoot, ['symbolic-ref', '--quiet', 'HEAD']);
    if (!ref.startsWith(branchPrefix)) return unavailable;
    return { kind: 'branch', worktreeRoot, name: ref.slice(branchPrefix.length) };
  } catch (error) {
    if (error.code !== 1) return unavailable;
    try {
      const hash = await git(worktreeRoot, ['rev-parse', '--short', 'HEAD']);
      return /^[a-f0-9]+$/.test(hash) ? { kind: 'detached', worktreeRoot, hash } : unavailable;
    } catch {
      return unavailable;
    }
  }
}

async function readLocalGitHead(cwd, pathOverride) {
  if (!isPosixDirectoryPath(cwd)) return unavailable;
  const git = await createGitRunner(pathOverride);
  return git ? readHead(git, cwd) : unavailable;
}

async function localGitBranches(cwd, pathOverride, expectedRoot) {
  if (!isPosixDirectoryPath(cwd) || !isPosixDirectoryPath(expectedRoot)) return unavailable;
  const git = await createGitRunner(pathOverride);
  if (!git) return unavailable;
  const head = await readHead(git, cwd);
  if (head.worktreeRoot !== expectedRoot) return unavailable;
  try {
    const refs = await git(expectedRoot, ['for-each-ref', '--sort=refname', '--format=%(refname:lstrip=2)', branchPrefix], {
      maxBuffer: 2 * 1024 * 1024,
    });
    return { kind: 'branches', head, branches: refs ? refs.split('\n') : [] };
  } catch {
    return unavailable;
  }
}

module.exports = { createGitRunner, readWorktree, readHead, readLocalGitHead, localGitBranches };
